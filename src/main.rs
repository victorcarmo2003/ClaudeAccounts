#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(float_literal_f32_fallback)]

mod claude;
mod tray;
mod ui;

use claude::{Config, Profile, Session};
use eframe::egui::{self, Color32, Margin, RichText};
use std::{
    collections::HashMap,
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
    Edit { idx: Option<usize>, name: String, email: String, dir: String, err: String, share: Option<usize>, msg: Option<(String, bool)> },
    Delete { idx: usize },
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
    nav: Nav,
    filter: String,
    modal: Modal,
    error: Option<String>,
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
        let mut sys = System::new();
        let running = claude::running_dirs(&mut sys);
        let app = App {
            cfg: Config::load(),
            sys,
            running,
            sessions: HashMap::new(),
            last_scan: Instant::now(),
            last_session_scan: Instant::now(),
            nav: Nav::Accounts,
            filter: String::new(),
            modal: Modal::None,
            error: None,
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
            if let Err(e) = r {
                self.error = Some(e);
            }
            self.running = claude::running_dirs(&mut self.sys);
            self.check_sessions(ctx);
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
                    self.modal = Modal::Edit { idx: None, name: String::new(), email: String::new(), dir: String::new(), err: String::new(), share: None, msg: None };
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
                self.modal = Modal::Edit {
                    idx: Some(i),
                    name: p.name.clone(),
                    email: p.email.clone(),
                    dir: p.dir.clone().unwrap_or_default(),
                    err: String::new(),
                    share: None,
                    msg: None,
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
                self.error = Some(format!("{added} conta(s) importada(s)."));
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

    // ---------- modais ----------
    fn modals(&mut self, ctx: &egui::Context) {
        let mut modal = std::mem::replace(&mut self.modal, Modal::None);
        let mut keep = true;
        let (esc, enter) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
        let mut launch: Option<Option<String>> = None;

        match &mut modal {
            Modal::None => keep = false,
            Modal::Edit { idx, name, email, dir, err, share, msg } => {
                let is_new = idx.is_none();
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
                    if let Some(i) = *idx {
                        ui.add_space(8.0);
                        ui.separator();
                        ui.label(RichText::new("Histórico do Code").strong());
                        ui.add(egui::Label::new(RichText::new("Fork: copia as conversas que faltam (cada conta fica com a sua lista, sem sobrescrever; backup antes). Sync: as duas contas passam a usar a MESMA pasta, sempre em dia. Reinicie a conta depois.").weak().small()).wrap_mode(egui::TextWrapMode::Wrap));
                        let others: Vec<usize> = (0..self.cfg.profiles.len()).filter(|&j| j != i).collect();
                        if others.is_empty() {
                            ui.label(RichText::new("Crie outra conta para compartilhar.").weak().small());
                        } else {
                            if share.map_or(true, |s| !others.contains(&s)) {
                                *share = Some(others[0]);
                            }
                            let cur = share.unwrap();
                            egui::ComboBox::from_id_salt("share_with")
                                .selected_text(self.cfg.profiles[cur].name.clone())
                                .show_ui(ui, |ui| {
                                    for &j in &others {
                                        ui.selectable_value(share, Some(j), self.cfg.profiles[j].name.clone());
                                    }
                                });
                            let (me, other) = (&self.cfg.profiles[i], &self.cfg.profiles[cur]);
                            let (md, od) = (claude::data_dir(me), claude::data_dir(other));
                            let (mn, on) = (me.name.clone(), other.name.clone());
                            let mut res = None;
                            ui.horizontal(|ui| {
                                if button(ui, "Fork → ela", Kind::Ghost, true, None).on_hover_text("Fork: copia as conversas desta conta que faltam na selecionada").clicked() {
                                    res = Some((claude::share_history(&md, &od, &on), on.clone()));
                                }
                                if button(ui, "Fork ← dela", Kind::Ghost, true, None).on_hover_text("Fork: copia as conversas da selecionada que faltam nesta conta").clicked() {
                                    res = Some((claude::share_history(&od, &md, &mn), mn.clone()));
                                }
                            });
                            let linked = claude::is_linked(&md);
                            let open_any = self.is_active(me) || self.is_active(other);
                            let mut lres = None;
                            ui.horizontal(|ui| {
                                if button(ui, "Sync com ela", Kind::Accent, !open_any && !linked, None)
                                    .on_hover_text("Sync: esta conta passa a usar a MESMA pasta de sessões da selecionada (junction), sem atraso entre as duas")
                                    .clicked()
                                {
                                    lres = Some(claude::link_history(&od, &md, &mn));
                                }
                                if linked && button(ui, "Desfazer sync", Kind::Ghost, !open_any, None).clicked() {
                                    lres = Some(claude::unlink_history(&md));
                                }
                            });
                            if linked {
                                ui.label(RichText::new("Sync ativo: esta conta compartilha a pasta de sessões com outra.").color(GREEN).small());
                            }
                            if open_any {
                                ui.label(RichText::new("Feche as duas contas para ativar ou desfazer o sync.").weak().small());
                            }
                            if let Some(r) = lres {
                                *msg = Some(match r {
                                    Ok(t) => (t, true),
                                    Err(e) => (e, false),
                                });
                            }
                            if let Some((r, target)) = res {
                                *msg = Some(match r {
                                    Ok(r) if r.copied == 0 => (format!("Nada novo: {target} já tem as {} conversa(s).", r.already), true),
                                    Ok(r) => (format!("{} conversa(s) copiada(s) para {target}. Reinicie {target} para aparecerem. Backup: {}", r.copied, r.backup.map(|b| b.display().to_string()).unwrap_or_default()), true),
                                    Err(e) => (e, false),
                                });
                            }
                        }
                        if let Some((t, ok)) = msg {
                            ui.add(egui::Label::new(RichText::new(t.as_str()).color(if *ok { GREEN } else { RED }).small()).wrap_mode(egui::TextWrapMode::Wrap));
                        }
                    }
                    if !err.is_empty() {
                        ui.add_space(4.0);
                        ui.colored_label(RED, err.as_str());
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
                    if n.is_empty() {
                        *err = "Dê um nome para a conta.".into();
                    } else if let Some(i) = *idx {
                        let p = &mut self.cfg.profiles[i];
                        p.name = n;
                        p.email = email.trim().to_string();
                        self.cfg.save();
                        keep = false;
                    } else {
                        let d = if dir.trim().is_empty() { claude::default_dir_for(&n) } else { dir.trim().to_string() };
                        let nd = claude::norm(&d);
                        if self.cfg.profiles.iter().any(|p| p.dir.as_deref().map(claude::norm) == Some(nd.clone())) {
                            *err = "Já existe uma conta usando essa pasta.".into();
                        } else if let Err(e) = std::fs::create_dir_all(&d) {
                            *err = e.to_string();
                        } else {
                            self.cfg.profiles.push(Profile { name: n, email: email.trim().to_string(), dir: Some(d) });
                            self.cfg.save();
                            self.check_sessions(ctx);
                            keep = false;
                        }
                    }
                }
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
        if esc {
            keep = false;
        }
        if keep {
            self.modal = modal;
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
        let modal_open = !matches!(self.modal, Modal::None);

        egui::SidePanel::left("nav")
            .exact_width(200.0)
            .resizable(false)
            .frame(egui::Frame::new().fill(SIDEBAR).inner_margin(Margin::same(14)))
            .show(ctx, |ui| {
                ui.add_enabled_ui(!modal_open, |ui| self.sidebar(ui));
            });

        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(24))).show(ctx, |ui| {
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
