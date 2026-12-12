#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::PathBuf,
    process::Command,
    sync::mpsc,
    time::{Duration, Instant},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

const ACCENT: Color32 = Color32::from_rgb(0xd9, 0x77, 0x57);
const OK: Color32 = Color32::from_rgb(0x6f, 0xbf, 0x73);
const PALETTE: [Color32; 6] = [
    Color32::from_rgb(0xd9, 0x77, 0x57),
    Color32::from_rgb(0x6f, 0xbf, 0x73),
    Color32::from_rgb(0x6a, 0xa9, 0xe8),
    Color32::from_rgb(0xc5, 0x8b, 0xe0),
    Color32::from_rgb(0xe6, 0xc3, 0x5c),
    Color32::from_rgb(0x5c, 0xc7, 0xc0),
];

// ---------------- config ----------------

#[derive(Serialize, Deserialize, Clone)]
struct Profile {
    name: String,
    /// None = pasta padrão do Claude (sem a flag).
    dir: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Config {
    exe_path: String,
    close_before_open: bool,
    profiles: Vec<Profile>,
}

fn home() -> PathBuf {
    PathBuf::from(env::var("USERPROFILE").unwrap_or_default())
}

fn config_path() -> PathBuf {
    PathBuf::from(env::var("APPDATA").unwrap_or_default())
        .join("ClaudeAccounts")
        .join("profiles.json")
}

fn default_exe() -> String {
    PathBuf::from(env::var("LOCALAPPDATA").unwrap_or_default())
        .join("Microsoft")
        .join("WindowsApps")
        .join("claude-desktop.exe")
        .to_string_lossy()
        .into_owned()
}

/// Descobre pastas `AppData\Claude-*` já existentes.
fn scan_existing() -> Vec<Profile> {
    let root = home().join("AppData");
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(&root) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(rest) = n.strip_prefix("Claude-") {
                if e.path().is_dir() && !rest.is_empty() {
                    out.push(Profile { name: rest.to_string(), dir: Some(e.path().to_string_lossy().into_owned()) });
                }
            }
        }
    }
    out
}

impl Config {
    fn load() -> Self {
        if let Ok(s) = fs::read_to_string(config_path()) {
            if let Ok(c) = serde_json::from_str(&s) {
                return c;
            }
        }
        let mut profiles = vec![Profile { name: "Padrão".into(), dir: None }];
        profiles.extend(scan_existing());
        let c = Config { exe_path: default_exe(), close_before_open: true, profiles };
        c.save();
        c
    }

    fn save(&self) {
        let p = config_path();
        if let Some(d) = p.parent() {
            let _ = fs::create_dir_all(d);
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let _ = fs::write(p, s);
        }
    }
}

// ---------------- processos ----------------

fn norm(p: &str) -> String {
    p.trim_matches('"').trim_end_matches(['\\', '/']).to_lowercase()
}

fn refresh(sys: &mut System) {
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet).with_cmd(UpdateKind::Always),
    );
}

/// Processos do app desktop (MSIX). Não inclui o Claude Code CLI.
fn desktop_procs(sys: &System) -> impl Iterator<Item = &sysinfo::Process> {
    sys.processes().values().filter(|p| {
        p.name().to_string_lossy().eq_ignore_ascii_case("claude.exe")
            && p.exe().map_or(false, |e| e.to_string_lossy().contains("\\WindowsApps\\Claude_"))
    })
}

/// Pastas de dados em uso ("default" quando sem a flag).
fn running_dirs(sys: &mut System) -> Vec<String> {
    refresh(sys);
    let mut v: Vec<String> = desktop_procs(sys)
        .map(|p| {
            p.cmd()
                .iter()
                .find_map(|a| a.to_string_lossy().strip_prefix("--user-data-dir=").map(norm))
                .unwrap_or_else(|| "default".into())
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

fn close_claude(sys: &mut System) -> Result<(), String> {
    refresh(sys);
    for p in desktop_procs(sys) {
        p.kill();
    }
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(250));
        if running_dirs(sys).is_empty() {
            return Ok(());
        }
    }
    Err("Não consegui fechar o Claude por completo.".into())
}

fn launch(exe: &str, dir: &Option<String>, close: bool) -> Result<(), String> {
    if !PathBuf::from(exe).exists() {
        return Err(format!("Executável não encontrado: {exe}"));
    }
    if let Some(d) = dir {
        fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    if close {
        close_claude(&mut System::new())?;
    }
    let mut cmd = Command::new(exe);
    if let Some(d) = dir {
        cmd.arg(format!("--user-data-dir={d}"));
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

// ---------------- UI ----------------

enum Modal {
    None,
    New { name: String, dir: String, err: String },
    Rename { idx: usize, name: String },
    Remove { idx: usize },
}

struct App {
    cfg: Config,
    sys: System,
    running: Vec<String>,
    last_scan: Instant,
    modal: Modal,
    status: Option<(String, bool)>, // (texto, é_erro)
    busy: bool,
    rx: mpsc::Receiver<Result<(), String>>,
    tx: mpsc::Sender<Result<(), String>>,
}

impl App {
    fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        let mut sys = System::new();
        let running = running_dirs(&mut sys);
        App { cfg: Config::load(), sys, running, last_scan: Instant::now(), modal: Modal::None, status: None, busy: false, rx, tx }
    }

    fn is_active(&self, p: &Profile) -> bool {
        let key = p.dir.as_deref().map(norm).unwrap_or_else(|| "default".into());
        self.running.contains(&key)
    }

    fn spawn_launch(&mut self, ctx: &egui::Context, dir: Option<String>) {
        self.busy = true;
        self.status = None;
        let (exe, close, tx, ctx) = (self.cfg.exe_path.clone(), self.cfg.close_before_open, self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(launch(&exe, &dir, close));
            ctx.request_repaint();
        });
    }

    fn spawn_close(&mut self, ctx: &egui::Context) {
        self.busy = true;
        self.status = None;
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = tx.send(close_claude(&mut System::new()));
            ctx.request_repaint();
        });
    }

    fn card(&mut self, ui: &mut egui::Ui, idx: usize) {
        let p = self.cfg.profiles[idx].clone();
        let active = self.is_active(&p);
        let stroke = if active { OK } else { Color32::from_gray(60) };
        egui::Frame::group(ui.style()).stroke(egui::Stroke::new(1.0_f32, stroke)).corner_radius(10.0).inner_margin(12.0).show(ui, |ui| {
            ui.set_width(250.0);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                let h = p.name.chars().fold(0usize, |a, c| a.wrapping_mul(31).wrapping_add(c as usize));
                ui.painter().circle_filled(rect.center(), 18.0, PALETTE[h % PALETTE.len()]);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    p.name.chars().next().unwrap_or('?').to_uppercase().to_string(),
                    egui::FontId::proportional(17.0),
                    Color32::from_rgb(0x1a, 0x18, 0x14),
                );
                ui.vertical(|ui| {
                    ui.label(RichText::new(&p.name).strong().size(15.0));
                    if active {
                        ui.label(RichText::new("aberta agora").color(OK).small());
                    }
                });
            });
            ui.add_space(4.0);
            ui.label(RichText::new(p.dir.as_deref().unwrap_or("(pasta padrão do Claude)")).monospace().small().weak());
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let label = if active { "Reabrir" } else { "Abrir" };
                let btn = egui::Button::new(RichText::new(label).color(Color32::from_rgb(0x1a, 0x18, 0x14)).strong()).fill(ACCENT);
                if ui.add_enabled(!self.busy, btn).clicked() {
                    self.spawn_launch(ui.ctx(), p.dir.clone());
                }
                if let Some(d) = &p.dir {
                    if ui.small_button("Pasta").on_hover_text("Abrir pasta no Explorer").clicked() {
                        let _ = Command::new("explorer").arg(d).spawn();
                    }
                    if ui.small_button("Renomear").clicked() {
                        self.modal = Modal::Rename { idx, name: p.name.clone() };
                    }
                    if ui.small_button("✕").on_hover_text("Remover da lista (não apaga dados)").clicked() {
                        self.modal = Modal::Remove { idx };
                    }
                }
            });
        });
    }

    fn modals(&mut self, ctx: &egui::Context) {
        let mut next: Option<Modal> = None;
        match &mut self.modal {
            Modal::None => {}
            Modal::New { name, dir, err } => {
                egui::Window::new("Nova conta").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.label("Nome");
                    ui.text_edit_singleline(name).request_focus();
                    ui.add_space(6.0);
                    ui.label("Pasta de dados (opcional)");
                    ui.horizontal(|ui| {
                        ui.add(egui::TextEdit::singleline(dir).hint_text("Padrão: AppData\\Claude-Nome").desired_width(260.0));
                        if ui.button("Escolher…").clicked() {
                            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                                *dir = p.to_string_lossy().into_owned();
                            }
                        }
                    });
                    if !err.is_empty() {
                        ui.colored_label(Color32::LIGHT_RED, err.as_str());
                    }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            next = Some(Modal::None);
                        }
                        if ui.button("Criar").clicked() {
                            let n = name.trim().to_string();
                            let d = if dir.trim().is_empty() {
                                let slug: String = n.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
                                home().join("AppData").join(format!("Claude-{slug}")).to_string_lossy().into_owned()
                            } else {
                                dir.trim().to_string()
                            };
                            if n.is_empty() {
                                *err = "Dê um nome para a conta.".into();
                            } else if self.cfg.profiles.iter().any(|p| p.dir.as_deref().map(norm) == Some(norm(&d))) {
                                *err = "Já existe uma conta usando essa pasta.".into();
                            } else if let Err(e) = fs::create_dir_all(&d) {
                                *err = e.to_string();
                            } else {
                                self.cfg.profiles.push(Profile { name: n, dir: Some(d) });
                                self.cfg.save();
                                next = Some(Modal::None);
                            }
                        }
                    });
                });
            }
            Modal::Rename { idx, name } => {
                egui::Window::new("Renomear conta").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.text_edit_singleline(name).request_focus();
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            next = Some(Modal::None);
                        }
                        if ui.button("Salvar").clicked() && !name.trim().is_empty() {
                            self.cfg.profiles[*idx].name = name.trim().to_string();
                            self.cfg.save();
                            next = Some(Modal::None);
                        }
                    });
                });
            }
            Modal::Remove { idx } => {
                egui::Window::new("Remover conta").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
                    ui.label(format!("Remover \"{}\" da lista?\nA pasta e os dados NÃO serão apagados.", self.cfg.profiles[*idx].name));
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            next = Some(Modal::None);
                        }
                        if ui.button("Remover").clicked() {
                            self.cfg.profiles.remove(*idx);
                            self.cfg.save();
                            next = Some(Modal::None);
                        }
                    });
                });
            }
        }
        if let Some(m) = next {
            self.modal = m;
        }
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Ok(r) = self.rx.try_recv() {
            self.busy = false;
            if let Err(e) = r {
                self.status = Some((e, true));
            }
            self.running = running_dirs(&mut self.sys);
        }
        if self.last_scan.elapsed() > Duration::from_secs(3) && !self.busy {
            self.running = running_dirs(&mut self.sys);
            self.last_scan = Instant::now();
        }
        ctx.request_repaint_after(Duration::from_secs(3));

        egui::TopBottomPanel::top("top").show(ctx, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.heading("Claude Accounts");
                    ui.label(RichText::new("Abra o Claude Desktop com a conta que quiser.").weak());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let add = egui::Button::new(RichText::new("+ Nova conta").color(Color32::from_rgb(0x1a, 0x18, 0x14)).strong()).fill(ACCENT);
                    if ui.add(add).clicked() {
                        self.modal = Modal::New { name: String::new(), dir: String::new(), err: String::new() };
                    }
                    if ui.add_enabled(!self.busy, egui::Button::new("Fechar Claude")).clicked() {
                        self.spawn_close(ctx);
                    }
                });
            });
            ui.add_space(8.0);
        });

        egui::TopBottomPanel::bottom("bottom").show(ctx, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.cfg.close_before_open, "Fechar o Claude aberto antes de trocar");
                if ui.small_button("alterar exe").clicked() {
                    if let Some(p) = rfd::FileDialog::new().add_filter("Executável", &["exe"]).pick_file() {
                        self.cfg.exe_path = p.to_string_lossy().into_owned();
                    }
                }
                ui.label(RichText::new(&self.cfg.exe_path).monospace().small().weak());
            });
            self.cfg.save_if_changed();
            ui.add_space(6.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            if self.busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Trabalhando…");
                });
            }
            if let Some((msg, err)) = &self.status {
                ui.colored_label(if *err { Color32::LIGHT_RED } else { OK }, msg);
            }
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for i in 0..self.cfg.profiles.len() {
                        self.card(ui, i);
                    }
                });
            });
        });

        self.modals(ctx);
    }
}

impl Config {
    /// Persiste mudanças feitas direto pelos widgets (checkbox / exe).
    fn save_if_changed(&self) {
        if let Ok(s) = fs::read_to_string(config_path()) {
            if let Ok(old) = serde_json::from_str::<Config>(&s) {
                if old.close_before_open == self.close_before_open && old.exe_path == self.exe_path {
                    return;
                }
            }
        }
        self.save();
    }
}

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([860.0, 560.0]).with_min_inner_size([420.0, 320.0]).with_title("Claude Accounts"),
        ..Default::default()
    };
    eframe::run_native("Claude Accounts", opts, Box::new(|_| Ok(Box::new(App::new()))))
}
