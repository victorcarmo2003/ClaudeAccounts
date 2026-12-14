#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(float_literal_f32_fallback)]

mod claude;
mod tray;
mod updater;
mod ui;

use claude::{Config, Profile, Session};
use eframe::egui::{self, Color32, Margin, RichText};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::mpsc,
    time::{Duration, Instant},
};
use sysinfo::System;
use ui::*;

#[derive(PartialEq, Clone, Copy)]
enum Nav {
    Accounts,
    Settings,
    About,
}

enum Modal {
    None,
    /// idx = None → nova conta.
    Edit { idx: Option<usize>, name: String, email: String, dir: String, err: String, share: Option<usize>, mode: usize, was_linked: bool },
    Delete { idx: usize },
    /// Executando fork/sync com etapas visíveis.
    Progress { title: String, steps: Vec<String>, rx: mpsc::Receiver<Prog>, result: Option<Result<String, String>> },
}

enum Prog {
    Step(String),
    Done(Result<String, String>),
}

enum Job {
    Fork { from: PathBuf, to: PathBuf, name: String },
    Sync { from: PathBuf, to: PathBuf, name: String },
}

enum Act {
    Launch(usize),
    Edit(usize),
    Delete(usize),
}

struct App {
    cfg: Config,
    sys: System,
    running: Vec<String>,
    sessions: HashMap<String, Session>,
    last_scan: Instant,
    last_session_scan: Instant,
    last_pending: Instant,
    last_mirror: Instant,
    mirroring: std::sync::Arc<std::sync::atomic::AtomicBool>,
    nav: Nav,
    filter: String,
    modal: Modal,
    error: Option<String>,
    notice: Option<String>,
    update: Option<updater::UpdateInfo>,
    updating: bool,
    urx: mpsc::Receiver<Result<Option<updater::UpdateInfo>, String>>,
    utx: mpsc::Sender<Result<Option<updater::UpdateInfo>, String>>,
    manual_check: bool,
    busy: bool,
    rx: mpsc::Receiver<Result<(), String>>,
    tx: mpsc::Sender<Result<(), String>>,
    srx: mpsc::Receiver<Vec<(String, Session)>>,
    stx: mpsc::Sender<Vec<(String, Session)>>,
    _tray: Option<tray_icon::TrayIcon>,
    logo: egui::TextureHandle,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let ctx = &cc.egui_ctx;
        if let Ok(h) = cc.window_handle() {
            if let RawWindowHandle::Win32(w) = h.as_raw() {
                tray::set_hwnd(w.hwnd.get());
            }
        }
        setup_style(ctx);
        let (tx, rx) = mpsc::channel();
        let (stx, srx) = mpsc::channel();
        let (utx, urx) = mpsc::channel();
        let mut sys = System::new();
        let running = claude::running_dirs(&mut sys);
        let app = App {
            cfg: Config::load(),
            sys,
            running,
            sessions: HashMap::new(),
            last_scan: Instant::now(),
            last_session_scan: Instant::now(),
            last_pending: Instant::now(),
            last_mirror: Instant::now(),
            mirroring: Default::default(),
            nav: Nav::Accounts,
            filter: String::new(),
            modal: Modal::None,
            error: None,
            notice: None,
            update: None,
            updating: false,
            urx,
            utx,
            manual_check: false,
            busy: false,
            rx,
            tx,
            srx,
            stx,
            _tray: tray::create(),
            logo: ctx.load_texture(
                "logo",
                egui::ColorImage::from_rgba_unmultiplied([64, 64], tray::ICON64),
                egui::TextureOptions::LINEAR,
            ),
        };
        app.check_sessions(ctx);
        updater::cleanup_old();
        if app.cfg.check_updates {
            app.check_update(ctx);
        }
        app
    }

    fn is_active(&self, p: &Profile) -> bool {
        self.running.contains(&claude::profile_key(p))
    }

    fn check_sessions(&self, ctx: &egui::Context) {
        let items: Vec<_> = self.cfg.profiles.iter().map(|p| (claude::profile_key(p), claude::data_dir(p))).collect();
        let (tx, ctx) = (self.stx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let out = items.into_iter().map(|(k, d)| (k, claude::check_session(&d))).collect();
            let _ = tx.send(out);
            ctx.request_repaint();
        });
    }

    fn check_update(&self, ctx: &egui::Context) {
        let (tx, ctx) = (self.utx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(updater::check());
            ctx.request_repaint();
        });
    }

    fn spawn_launch(&mut self, ctx: &egui::Context, dir: Option<String>) {
        self.busy = true;
        self.error = None;
        let (exe, close, tx, ctx) = (self.cfg.exe_path.clone(), self.cfg.close_before_open, self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(claude::launch(&exe, &dir, close));
            ctx.request_repaint();
        });
    }

    fn spawn_close(&mut self, ctx: &egui::Context) {
        self.busy = true;
        self.error = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(claude::close_claude(&mut System::new()));
            ctx.request_repaint();
        });
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Ok(r) = self.rx.try_recv() {
            self.busy = false;
            self.updating = false;
            if let Err(e) = r {
                self.error = Some(e);
            }
            self.running = claude::running_dirs(&mut self.sys);
            self.check_sessions(ctx);
        }
        while let Ok(r) = self.urx.try_recv() {
            match r {
                Ok(Some(u)) => self.update = Some(u),
                Ok(None) if self.manual_check => self.notice = Some(format!("Você já está na versão mais recente (v{}).", updater::CURRENT)),
                Err(e) if self.manual_check => self.error = Some(e),
                _ => {}
            }
            self.manual_check = false;
        }
        while let Ok(list) = self.srx.try_recv() {
            for (k, s) in list {
                // Banco travado (conta aberta) → mantém o último estado conhecido.
                if s == Session::Unknown && self.sessions.contains_key(&k) {
                    continue;
                }
                self.sessions.insert(k, s);
            }
        }
        if !self.busy && self.last_scan.elapsed() > Duration::from_secs(3) {
            self.running = claude::running_dirs(&mut self.sys);
            self.last_scan = Instant::now();
        }
        if !self.busy && self.last_session_scan.elapsed() > Duration::from_secs(60) {
            self.check_sessions(ctx);
            self.last_session_scan = Instant::now();
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    // ---------- sidebar ----------
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(egui::vec2(32.0, 32.0)));
            ui.vertical(|ui| {
                ui.add_space(2.0);
                ui.label(RichText::new("Claude").strong().size(15.0));
                ui.label(RichText::new("Accounts").weak().size(12.0));
            });
        });
        ui.add_space(18.0);
        let count = self.cfg.profiles.len();
        if nav_item(ui, "Contas", Some(count), self.nav == Nav::Accounts).clicked() {
            self.nav = Nav::Accounts;
        }
        if nav_item(ui, "Configurações", None, self.nav == Nav::Settings).clicked() {
            self.nav = Nav::Settings;
        }
        if nav_item(ui, "Sobre", None, self.nav == Nav::About).clicked() {
            self.nav = Nav::About;
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            ui.label(RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).weak().small());
            ui.add_space(4.0);
            let w = ui.available_width();
            ui.allocate_ui(egui::vec2(w, 34.0), |ui| {
                if button(ui, "Fechar Claude", Kind::Ghost, !self.busy, Some(w)).on_hover_text("Encerra todas as janelas do Claude Desktop").clicked() {
                    self.spawn_close(ui.ctx());
                }
            });
        });
    }

    // ---------- contas ----------
    fn accounts(&mut self, ui: &mut egui::Ui) {
        let mut act: Option<Act> = None;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.heading("Contas");
                ui.label(RichText::new("Escolha qual conta abrir no Claude Desktop.").weak());
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if button(ui, "+ Nova conta", Kind::Accent, true, None).clicked() {
                    self.modal = Modal::Edit { idx: None, name: String::new(), email: String::new(), dir: String::new(), err: String::new(), share: None, mode: 0, was_linked: false };
                }
                ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Buscar…").desired_width(160.0));
            });
        });
        ui.add_space(10.0);

        if self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(RichText::new("Trabalhando…").weak());
            });
        }
        if let Some(n) = &self.notice {
            egui::Frame::new().fill(Color32::from_rgb(0x20, 0x30, 0x1f)).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.colored_label(Color32::from_rgb(0xcf, 0xe8, 0xd0), n);
            });
            ui.add_space(8.0);
        }
        if let Some(e) = &self.error {
            egui::Frame::new().fill(Color32::from_rgb(0x3a, 0x23, 0x20)).corner_radius(8).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.colored_label(Color32::from_rgb(0xf3, 0xc9, 0xc6), e);
            });
            ui.add_space(8.0);
        }

        let q = self.filter.trim().to_lowercase();
        // Abertas primeiro (ordem estável); as linhas deslizam até a nova posição.
        let mut order: Vec<usize> = (0..self.cfg.profiles.len())
            .filter(|&i| {
                let p = &self.cfg.profiles[i];
                q.is_empty() || p.name.to_lowercase().contains(&q) || p.email.to_lowercase().contains(&q)
            })
            .collect();
        order.sort_by_key(|&i| !self.is_active(&self.cfg.profiles[i]));
        const ROW_H: f32 = 66.0;
        const STEP: f32 = ROW_H + 8.0;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if order.is_empty() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| ui.label(RichText::new("Nenhuma conta encontrada.").weak()));
                return;
            }
            let (area, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), order.len() as f32 * STEP), egui::Sense::hover());
            let mut rows: Vec<(f32, usize)> = vec![];
            for (pos, &i) in order.iter().enumerate() {
                let key = claude::profile_key(&self.cfg.profiles[i]);
                let y = ui.ctx().animate_value_with_time(egui::Id::new(("rowy", &key)), pos as f32 * STEP, 0.35);
                rows.push((y, i));
            }
            // quem está em movimento desenha por cima
            rows.sort_by(|a, b| (a.0 % STEP).partial_cmp(&(b.0 % STEP)).unwrap_or(std::cmp::Ordering::Equal).reverse());
            for (y, i) in rows {
                let p = self.cfg.profiles[i].clone();
                let key = claude::profile_key(&p);
                let active = self.is_active(&p);
                let sess = self.sessions.get(&key).copied().unwrap_or(Session::Unknown);
                let rect = egui::Rect::from_min_size(area.min + egui::vec2(0.0, y), egui::vec2(area.width(), ROW_H));
                if let Some(a) = account_row(ui, rect, i, &key, &p, active, sess, self.busy) {
                    act = Some(a);
                }
            }
        });

        match act {
            Some(Act::Launch(i)) => {
                let dir = self.cfg.profiles[i].dir.clone();
                self.spawn_launch(ui.ctx(), dir);
            }
            Some(Act::Edit(i)) => {
                let p = &self.cfg.profiles[i];
                let partner = self.sync_partner(i);
                let was_linked = partner.is_some();
                let (share, mode) = match (&p.pending, partner) {
                    (Some(pd), _) => (self.cfg.profiles.iter().position(|x| claude::profile_key(x) == pd.from), pd.mode as usize),
                    (None, Some(j)) => (Some(j), 2),
                    _ => (None, 0),
                };
                self.modal = Modal::Edit {
                    idx: Some(i),
                    name: p.name.clone(),
                    email: p.email.clone(),
                    dir: p.dir.clone().unwrap_or_default(),
                    err: String::new(),
                    share,
                    mode,
                    was_linked,
                };
            }
            Some(Act::Delete(i)) => self.modal = Modal::Delete { idx: i },
            None => {}
        }
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.heading("Configurações");
        ui.add_space(12.0);
        card(ui, |ui| {
            if ui.checkbox(&mut self.cfg.close_before_open, "Fechar o Claude aberto antes de trocar de conta").changed() {
                self.cfg.save();
            }
            ui.label(RichText::new("Desligado: abre outra instância sem fechar a atual.").weak().small());
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(RichText::new("Executável do Claude Desktop").strong());
            ui.label(RichText::new(&self.cfg.exe_path).monospace().small().weak());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if button(ui, "Alterar…", Kind::Ghost, true, None).clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Executável", &["exe"]).pick_file() {
                        self.cfg.exe_path = p.to_string_lossy().into_owned();
                        self.cfg.save();
                    }
                }
                if button(ui, "Restaurar padrão", Kind::Ghost, true, None).clicked() {
                    self.cfg.exe_path = claude::default_exe();
                    self.cfg.save();
                }
            });
            if !std::path::Path::new(&self.cfg.exe_path).exists() {
                ui.colored_label(RED, "Arquivo não encontrado.");
            }
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(RichText::new(format!("Atualizações · v{}", updater::CURRENT)).strong());
            if ui.checkbox(&mut self.cfg.check_updates, "Verificar atualizações ao abrir").changed() {
                self.cfg.save();
            }
            ui.add_space(4.0);
            if button(ui, "Verificar agora", Kind::Ghost, !self.manual_check, None).clicked() {
                self.manual_check = true;
                self.check_update(ui.ctx());
            }
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.label(RichText::new("Importar pastas existentes").strong());
            ui.label(RichText::new("Procura por AppData\\Claude-* e adiciona as que ainda não estão na lista.").weak().small());
            ui.add_space(4.0);
            if button(ui, "Procurar agora", Kind::Ghost, true, None).clicked() {
                let mut added = 0;
                for p in claude::scan_existing() {
                    let k = claude::profile_key(&p);
                    if !self.cfg.profiles.iter().any(|x| claude::profile_key(x) == k) {
                        self.cfg.profiles.push(p);
                        added += 1;
                    }
                }
                self.cfg.save();
                self.notice = Some(format!("{added} conta(s) importada(s)."));
                self.check_sessions(ui.ctx());
            }
        });
    }

    fn about(&mut self, ui: &mut egui::Ui) {
        ui.heading("Sobre");
        ui.add_space(12.0);
        let para = |ui: &mut egui::Ui, t: &str| {
            ui.add(egui::Label::new(RichText::new(t)).wrap_mode(egui::TextWrapMode::Wrap));
        };
        card(ui, |ui| {
            ui.set_max_width(520.0);
            ui.label(RichText::new("Como funciona").strong());
            para(ui, "Cada conta é uma pasta de dados separada. Ao clicar em Launch, o app fecha o Claude aberto (se você deixar essa opção ligada) e abre de novo apontando para a pasta da conta:");
            ui.label(RichText::new("claude-desktop.exe --user-data-dir=\"<pasta>\"").monospace().small());
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.set_max_width(520.0);
            ui.label(RichText::new("Organização sugerida").strong());
            para(ui, "Crie uma pasta por conta dentro de AppData, no formato Claude-Nome, por exemplo Claude-Work e Claude-Pessoal. O app já vem com a Claude-Work de exemplo e encontra sozinho as pastas com esse padrão.");
        });
        ui.add_space(8.0);
        card(ui, |ui| {
            ui.set_max_width(520.0);
            ui.label(RichText::new("Sessão expirada").strong());
            para(ui, "A situação da sessão vem do cookie de login guardado na pasta da conta. Com a conta aberta o arquivo fica travado, então o último estado conhecido é mantido.");
        });
    }

    fn start_job(&mut self, ctx: &egui::Context, title: &str, job: Job) -> Modal {
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let tx2 = tx.clone();
            let c2 = ctx.clone();
            let mut step = move |s: &str| {
                let _ = tx2.send(Prog::Step(s.to_string()));
                c2.request_repaint();
                std::thread::sleep(Duration::from_millis(350)); // dá tempo de enxergar cada etapa
            };
            let r = match job {
                Job::Fork { from, to, name } => claude::share_history(&from, &to, &name, &mut step).map(|r| {
                    if r.copied == 0 {
                        format!("Nada novo: {name} já tem as {} conversa(s). Nada foi alterado.", r.already)
                    } else {
                        format!("{} conversa(s) copiada(s) para {name}. Reinicie {name} para aparecerem.", r.copied)
                    }
                }),
                Job::Sync { from, to, name } => claude::mirror(&from, &to, &name, true, &mut step).map(|n| {
                    format!("Sync ativo com {name}: {n} conversa(s) espelhada(s). As duas contas se mantêm em dia enquanto este app estiver aberto (bandeja). Reinicie a conta para ver novas conversas na lista.")
                }),
            };
            let _ = tx.send(Prog::Done(r));
            ctx.request_repaint();
        });
        Modal::Progress { title: title.to_string(), steps: vec![], rx, result: None }
    }

    /// Conta com quem `i` está em Sync (nos dois sentidos).
    fn sync_partner(&self, i: usize) -> Option<usize> {
        let k = claude::profile_key(&self.cfg.profiles[i]);
        if let Some(w) = &self.cfg.profiles[i].sync_with {
            if let Some(j) = self.cfg.profiles.iter().position(|x| &claude::profile_key(x) == w) {
                return Some(j);
            }
        }
        self.cfg.profiles.iter().position(|x| x.sync_with.as_deref() == Some(k.as_str()))
    }

    /// Aplica a escolha "Puxar histórico" ao salvar. `Ok(None)` = nada a mostrar.
    fn history_action(&mut self, ctx: &egui::Context, t: usize, mode: usize, share: Option<usize>, was_linked: bool) -> Result<Option<Modal>, String> {
        let tname = self.cfg.profiles[t].name.clone();
        let tdata = claude::data_dir(&self.cfg.profiles[t]);
        let eff = if share.is_none() { 0 } else { mode };
        if eff == 0 {
            if was_linked {
                let k = claude::profile_key(&self.cfg.profiles[t]);
                self.cfg.profiles[t].sync_with = None;
                for p in self.cfg.profiles.iter_mut() {
                    if p.sync_with.as_deref() == Some(k.as_str()) {
                        p.sync_with = None;
                    }
                }
                self.cfg.save();
                self.notice = Some(format!("Sync de {tname} desativado. As conversas continuam como estão em cada conta."));
                return Ok(None);
            }
            if self.cfg.profiles[t].pending.take().is_some() {
                self.cfg.save();
            }
            return Ok(None);
        }
        if was_linked {
            return if eff == 2 { Ok(None) } else { Err("Esta conta está em Sync. Escolha Nenhum para desativar antes.".into()) };
        }
        let s = share.unwrap();
        let sname = self.cfg.profiles[s].name.clone();
        let sdata = claude::data_dir(&self.cfg.profiles[s]);
        if !claude::has_sessions(&tdata) {
            self.cfg.profiles[t].pending = Some(claude::Pending { mode: eff as u8, from: claude::profile_key(&self.cfg.profiles[s]) });
            self.cfg.save();
            self.notice = Some(format!("Histórico agendado: {tname} vai puxar de {sname} ({}) depois do primeiro login.", if eff == 2 { "Sync" } else { "Fork" }));
            return Ok(None);
        }
        if !claude::has_sessions(&sdata) {
            return Err(format!("{sname} ainda não tem histórico do Code."));
        }
        self.cfg.profiles[t].pending = None;
        if eff == 2 {
            self.cfg.profiles[t].sync_with = Some(claude::profile_key(&self.cfg.profiles[s]));
            self.cfg.save();
            return Ok(Some(self.start_job(ctx, "Ativando sync", Job::Sync { from: sdata, to: tdata, name: sname })));
        }
        self.cfg.save();
        Ok(Some(self.start_job(ctx, "Puxando histórico (fork)", Job::Fork { from: sdata, to: tdata, name: tname })))
    }

    /// Mantém as contas em Sync em dia (roda em segundo plano, sem travar a interface).
    fn mirror_tick(&mut self) {
        use std::sync::atomic::Ordering;
        if self.last_mirror.elapsed() < Duration::from_secs(5) || self.mirroring.load(Ordering::Relaxed) {
            return;
        }
        self.last_mirror = Instant::now();
        let mut pairs = vec![];
        for p in &self.cfg.profiles {
            if let Some(w) = &p.sync_with {
                if let Some(o) = self.cfg.profiles.iter().find(|x| &claude::profile_key(x) == w) {
                    let (a, b) = (claude::data_dir(p), claude::data_dir(o));
                    if claude::has_sessions(&a) && claude::has_sessions(&b) {
                        pairs.push((a, b, p.name.clone()));
                    }
                }
            }
        }
        if pairs.is_empty() {
            return;
        }
        self.mirroring.store(true, Ordering::Relaxed);
        let flag = self.mirroring.clone();
        std::thread::spawn(move || {
            for (a, b, n) in pairs {
                let _ = claude::mirror(&a, &b, &n, false, &mut |_| {});
            }
            flag.store(false, Ordering::Relaxed);
        });
    }

    /// Roda o histórico agendado quando a conta já fez login (e, no Sync, as duas estão fechadas).
    fn apply_pending(&mut self, ctx: &egui::Context) {
        if !matches!(self.modal, Modal::None) || self.busy {
            return;
        }
        for t in 0..self.cfg.profiles.len() {
            let Some(pd) = self.cfg.profiles[t].pending.clone() else { continue };
            let Some(s) = self.cfg.profiles.iter().position(|x| claude::profile_key(x) == pd.from) else {
                self.cfg.profiles[t].pending = None;
                self.cfg.save();
                continue;
            };
            if !claude::has_sessions(&claude::data_dir(&self.cfg.profiles[t])) || !claude::has_sessions(&claude::data_dir(&self.cfg.profiles[s])) {
                continue;
            }
            if let Ok(Some(m)) = self.history_action(ctx, t, pd.mode as usize, Some(s), false) {
                self.modal = m;
            }
            break;
        }
    }

    // ---------- modais ----------
    fn modals(&mut self, ctx: &egui::Context) {
        let mut modal = std::mem::replace(&mut self.modal, Modal::None);
        let mut keep = true;
        let (esc, enter) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
        let mut launch: Option<Option<String>> = None;
        let mut next: Option<Modal> = None;

        match &mut modal {
            Modal::None => keep = false,
            Modal::Edit { idx, name, email, dir, err, share, mode, was_linked } => {
                let is_new = idx.is_none();
                let others: Vec<usize> = (0..self.cfg.profiles.len()).filter(|&j| Some(j) != *idx).collect();
                let mut submit = enter;
                window(ctx, if is_new { "Nova conta" } else { "Editar conta" }).show(ctx, |ui| {
                    ui.set_width(380.0);
                    ui.label(RichText::new("Nome").weak());
                    ui.add(egui::TextEdit::singleline(name).desired_width(f32::INFINITY).hint_text("Ex.: Trabalho"));
                    ui.add_space(4.0);
                    ui.label(RichText::new("E-mail (só para você lembrar)").weak());
                    ui.add(egui::TextEdit::singleline(email).desired_width(f32::INFINITY).hint_text("voce@exemplo.com"));
                    ui.add_space(4.0);
                    ui.label(RichText::new("Pasta de dados").weak());
                    if is_new {
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(dir).desired_width(250.0).hint_text("Padrão: AppData\\Claude-Nome"));
                            if button(ui, "Escolher…", Kind::Ghost, true, None).clicked() {
                                if let Some(p) = rfd::FileDialog::new().set_directory(claude::appdata_root()).pick_folder() {
                                    *dir = p.to_string_lossy().into_owned();
                                }
                            }
                        });
                    } else {
                        ui.label(RichText::new(if dir.is_empty() { "(pasta padrão do Claude)" } else { dir.as_str() }).monospace().small());
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.label(RichText::new("Puxar histórico do Code").strong());
                    if others.is_empty() {
                        ui.label(RichText::new("Crie outra conta para puxar histórico dela.").weak().small());
                    } else {
                        let cur = share.map(|j| self.cfg.profiles[j].name.clone()).unwrap_or_else(|| "Nenhum".into());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("De").weak());
                            egui::ComboBox::from_id_salt("share_from").width(220.0).selected_text(cur).show_ui(ui, |ui| {
                                if ui.selectable_label(share.is_none(), "Nenhum").clicked() {
                                    *share = None;
                                    *mode = 0;
                                }
                                for &j in &others {
                                    if ui.selectable_label(*share == Some(j), self.cfg.profiles[j].name.as_str()).clicked() {
                                        *share = Some(j);
                                        if *mode == 0 {
                                            *mode = 1;
                                        }
                                    }
                                }
                            });
                        });
                        ui.add_space(2.0);
                        let has_src = share.is_some();
                        ui.add_enabled_ui(has_src, |ui| segmented(ui, &mut *mode, &["Nenhum", "Fork", "Sync"], egui::Id::new("seg_mode")));
                        let eff = if has_src { *mode } else { 0 };
                        let hint = match eff {
                            1 => "Fork: copia as conversas que faltam. Cada conta fica com a sua lista.",
                            2 => "Sync: mantém as duas contas em dia, copiando as conversas nos dois sentidos enquanto este app estiver aberto.",
                            _ if *was_linked => "Salvar com Nenhum desativa o sync (as conversas continuam em cada conta).",
                            _ => "Nada será alterado. Fork e Sync só são aplicados ao salvar.",
                        };
                        ui.add(egui::Label::new(RichText::new(hint).weak().small()).wrap_mode(egui::TextWrapMode::Wrap));
                        if eff > 0 && !*was_linked {
                            let dst_dir = match *idx {
                                Some(i) => claude::data_dir(&self.cfg.profiles[i]),
                                None if dir.trim().is_empty() => std::path::PathBuf::from(claude::default_dir_for(name.trim())),
                                None => std::path::PathBuf::from(dir.trim()),
                            };
                            if !claude::has_sessions(&dst_dir) {
                                ui.add(egui::Label::new(RichText::new("Esta conta ainda não fez login: o histórico será puxado automaticamente depois do primeiro login.").color(AMBER).small()).wrap_mode(egui::TextWrapMode::Wrap));
                            }
                        }
                    }
                    if !err.is_empty() {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(RichText::new(err.as_str()).color(RED)).wrap_mode(egui::TextWrapMode::Wrap));
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if button(ui, "Salvar", Kind::Accent, true, None).clicked() {
                            submit = true;
                        }
                        if button(ui, "Cancelar", Kind::Ghost, true, None).clicked() {
                            keep = false;
                        }
                        if !is_new {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if button(ui, "Entrar de novo", Kind::Ghost, !self.busy, None)
                                    .on_hover_text("Abre o Claude com esta conta para você fazer login outra vez")
                                    .clicked()
                                {
                                    launch = Some(self.cfg.profiles[idx.unwrap()].dir.clone());
                                    keep = false;
                                }
                            });
                        }
                    });
                });
                if submit && keep {
                    let n = name.trim().to_string();
                    let target: Result<usize, String> = if n.is_empty() {
                        Err("Dê um nome para a conta.".into())
                    } else if let Some(i) = *idx {
                        let p = &mut self.cfg.profiles[i];
                        p.name = n;
                        p.email = email.trim().to_string();
                        self.cfg.save();
                        Ok(i)
                    } else {
                        let d = if dir.trim().is_empty() { claude::default_dir_for(&n) } else { dir.trim().to_string() };
                        let nd = claude::norm(&d);
                        if self.cfg.profiles.iter().any(|p| p.dir.as_deref().map(claude::norm) == Some(nd.clone())) {
                            Err("Já existe uma conta usando essa pasta.".into())
                        } else if let Err(e) = std::fs::create_dir_all(&d) {
                            Err(e.to_string())
                        } else {
                            self.cfg.profiles.push(Profile { name: n, email: email.trim().to_string(), dir: Some(d), pending: None, sync_with: None });
                            self.cfg.save();
                            self.check_sessions(ctx);
                            Ok(self.cfg.profiles.len() - 1)
                        }
                    };
                    match target {
                        Err(e) => *err = e,
                        Ok(t) => match self.history_action(ctx, t, *mode, *share, *was_linked) {
                            Ok(m) => {
                                next = m;
                                keep = false;
                            }
                            Err(e) if is_new => {
                                self.error = Some(format!("Conta criada, mas o histórico não foi puxado: {e}"));
                                keep = false;
                            }
                            Err(e) => *err = e,
                        },
                    }
                }
            }
            Modal::Progress { title, steps, rx, result } => {
                while let Ok(p) = rx.try_recv() {
                    match p {
                        Prog::Step(s) => steps.push(s),
                        Prog::Done(r) => *result = Some(r),
                    }
                }
                ctx.request_repaint();
                window(ctx, title.as_str()).show(ctx, |ui| {
                    ui.set_width(380.0);
                    let n = steps.len();
                    for (k, s) in steps.iter().enumerate() {
                        let last = k + 1 == n;
                        let st = match result {
                            None if last => StepState::Running,
                            Some(Err(_)) if last => StepState::Failed,
                            _ => StepState::Done,
                        };
                        step_row(ui, s, st);
                    }
                    ui.add_space(8.0);
                    match result {
                        None => {
                            ui.label(RichText::new("Aguarde…").weak());
                        }
                        Some(r) => {
                            let (t, ok) = match r {
                                Ok(t) => (t.as_str(), true),
                                Err(e) => (e.as_str(), false),
                            };
                            ui.add(egui::Label::new(RichText::new(t).color(if ok { GREEN } else { RED })).wrap_mode(egui::TextWrapMode::Wrap));
                            ui.add_space(8.0);
                            if button(ui, "Fechar", Kind::Accent, true, None).clicked() || enter {
                                keep = false;
                            }
                        }
                    }
                });
            }
            Modal::Delete { idx } => {
                let name = self.cfg.profiles[*idx].name.clone();
                window(ctx, "Remover conta").show(ctx, |ui| {
                    ui.label(format!("Remover \"{name}\" da lista?"));
                    ui.label(RichText::new("A pasta e os dados (login, histórico) NÃO são apagados.").weak().small());
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if button(ui, "Remover", Kind::Danger, true, None).clicked() || enter {
                            self.cfg.profiles.remove(*idx);
                            self.cfg.save();
                            keep = false;
                        }
                        if button(ui, "Cancelar", Kind::Ghost, true, None).clicked() {
                            keep = false;
                        }
                    });
                });
            }
        }
        if esc && !matches!(&modal, Modal::Progress { result: None, .. }) {
            keep = false;
        }
        if keep {
            self.modal = modal;
        }
        if let Some(mm) = next {
            self.modal = mm;
        }
        if let Some(d) = launch {
            self.spawn_launch(ctx, d);
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        tray::hide_if_minimized();
        self.poll(ctx);
        self.mirror_tick();
        if self.last_pending.elapsed() > Duration::from_secs(4) {
            self.last_pending = Instant::now();
            self.apply_pending(ctx);
        }
        let modal_open = !matches!(self.modal, Modal::None);

        egui::SidePanel::left("nav")
            .exact_width(200.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                ui.add_enabled_ui(!modal_open, |ui| self.sidebar(ui));
            });

        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(24))).show(ctx, |ui| {
            if let Some(u) = self.update.clone() {
                egui::Frame::new().fill(Color32::from_rgb(0x3a, 0x2a, 0x20)).stroke(egui::Stroke::new(1.0, ACCENT)).corner_radius(10).inner_margin(Margin::same(10)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Nova versão v{} disponível (você está na v{}).", u.version, updater::CURRENT)).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if button(ui, if self.updating { "Atualizando…" } else { "Atualizar agora" }, Kind::Accent, !self.updating, None).clicked() {
                                self.updating = true;
                                let (tx, ctx2) = (self.tx.clone(), ctx.clone());
                                std::thread::spawn(move || {
                                    // em caso de sucesso o app reinicia e esta thread nem chega ao send
                                    let _ = tx.send(updater::download_and_restart(&u).map(|_| ()));
                                    ctx2.request_repaint();
                                });
                            }
                            if !self.updating && button(ui, "Depois", Kind::Ghost, true, None).clicked() {
                                self.update = None;
                            }
                        });
                    });
                });
                ui.add_space(10.0);
            }
            ui.add_enabled_ui(!modal_open, |ui| match self.nav {
                Nav::Accounts => self.accounts(ui),
                Nav::Settings => self.settings(ui),
                Nav::About => self.about(ui),
            });
        });

        self.modals(ctx);
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([940.0, 600.0]).with_min_inner_size([700.0, 420.0]).with_title("Claude Accounts").with_icon(egui::IconData { rgba: tray::ICON64.to_vec(), width: 64, height: 64 }),
        ..Default::default()
    };
    eframe::run_native("Claude Accounts", opts, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
