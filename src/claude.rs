//! Config, processos do Claude Desktop e leitura da sessão.

use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Serialize, Deserialize, Clone)]
pub struct Profile {
    pub name: String,
    #[serde(default)]
    pub email: String,
    /// None = pasta padrão do Claude (sem a flag).
    pub dir: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub struct Config {
    pub exe_path: String,
    pub close_before_open: bool,
    pub profiles: Vec<Profile>,
}

fn home() -> PathBuf {
    PathBuf::from(env::var("USERPROFILE").unwrap_or_default())
}

fn config_path() -> PathBuf {
    PathBuf::from(env::var("APPDATA").unwrap_or_default()).join("ClaudeAccounts").join("profiles.json")
}

pub fn default_exe() -> String {
    PathBuf::from(env::var("LOCALAPPDATA").unwrap_or_default())
        .join("Microsoft")
        .join("WindowsApps")
        .join("claude-desktop.exe")
        .to_string_lossy()
        .into_owned()
}

/// %USERPROFILE%\AppData — onde ficam as pastas das contas.
pub fn appdata_root() -> PathBuf {
    home().join("AppData")
}

pub fn default_dir_for(name: &str) -> String {
    let slug: String = name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    home().join("AppData").join(format!("Claude-{slug}")).to_string_lossy().into_owned()
}

/// Descobre pastas `AppData\Claude-*` já existentes.
pub fn scan_existing() -> Vec<Profile> {
    let mut out = vec![];
    if let Ok(rd) = fs::read_dir(home().join("AppData")) {
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(rest) = n.strip_prefix("Claude-") {
                if e.path().is_dir() && !rest.is_empty() {
                    out.push(Profile { name: rest.to_string(), email: String::new(), dir: Some(e.path().to_string_lossy().into_owned()) });
                }
            }
        }
    }
    out
}

impl Config {
    pub fn load() -> Self {
        if let Ok(s) = fs::read_to_string(config_path()) {
            if let Ok(c) = serde_json::from_str(&s) {
                return c;
            }
        }
        let mut profiles = vec![Profile { name: "Padrão".into(), email: String::new(), dir: None }];
        profiles.extend(scan_existing());
        // Exemplo pronto para quem está começando: AppData\Claude-Work.
        if !profiles.iter().any(|p| p.name.eq_ignore_ascii_case("work")) {
            let d = default_dir_for("Work");
            if fs::create_dir_all(&d).is_ok() {
                profiles.push(Profile { name: "Work".into(), email: String::new(), dir: Some(d) });
            }
        }
        let c = Config { exe_path: default_exe(), close_before_open: true, profiles };
        c.save();
        c
    }

    pub fn save(&self) {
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

pub fn norm(p: &str) -> String {
    p.trim_matches('"').trim_end_matches(['\\', '/']).to_lowercase()
}

pub fn profile_key(p: &Profile) -> String {
    p.dir.as_deref().map(norm).unwrap_or_else(|| "default".into())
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
pub fn running_dirs(sys: &mut System) -> Vec<String> {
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

pub fn close_claude(sys: &mut System) -> Result<(), String> {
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

pub fn launch(exe: &str, dir: &Option<String>, close: bool) -> Result<(), String> {
    if !Path::new(exe).exists() {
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

// ---------------- sessão ----------------

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Session {
    /// Não deu para ler (arquivo travado, sem permissão…).
    Unknown,
    /// Sem cookie de login.
    NoLogin,
    /// Dias restantes (i64::MAX = cookie de sessão sem validade).
    Valid(i64),
    Expired,
}

/// Pasta de dados real de um perfil.
pub fn data_dir(p: &Profile) -> PathBuf {
    if let Some(d) = &p.dir {
        return PathBuf::from(d);
    }
    // Pasta padrão do app (MSIX): %LOCALAPPDATA%\Claude-Data\claude_<id>
    let base = PathBuf::from(env::var("LOCALAPPDATA").unwrap_or_default()).join("Claude-Data");
    if let Ok(rd) = fs::read_dir(&base) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("claude_") && e.path().is_dir() {
                return e.path();
            }
        }
    }
    PathBuf::from(env::var("APPDATA").unwrap_or_default()).join("Claude")
}

/// Lê a validade do cookie `sessionKey` de claude.ai no banco de cookies do Chromium.
/// Melhor esforço: o banco fica travado enquanto a conta está aberta.
pub fn check_session(dir: &Path) -> Session {
    let db = dir.join("Network").join("Cookies");
    if !db.exists() {
        return Session::NoLogin;
    }
    let tmp = env::temp_dir().join(format!("claude-accounts-{}.db", std::process::id() as u64 ^ fxhash(&db.to_string_lossy())));
    if fs::copy(&db, &tmp).is_err() {
        return Session::Unknown;
    }
    let res = (|| -> rusqlite::Result<Option<(i64, i64)>> {
        let c = rusqlite::Connection::open_with_flags(&tmp, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut st = c.prepare(
            "SELECT expires_utc, has_expires FROM cookies \
             WHERE host_key LIKE '%claude.ai' AND name = 'sessionKey' \
             ORDER BY expires_utc DESC LIMIT 1",
        )?;
        let mut rows = st.query([])?;
        Ok(match rows.next()? {
            Some(r) => Some((r.get(0)?, r.get(1)?)),
            None => None,
        })
    })();
    let _ = fs::remove_file(&tmp);
    match res {
        Err(_) => Session::Unknown,
        Ok(None) => Session::NoLogin,
        Ok(Some((_, 0))) => Session::Valid(i64::MAX),
        Ok(Some((exp, _))) => {
            // Chromium: microssegundos desde 1601-01-01.
            let unix = exp / 1_000_000 - 11_644_473_600;
            let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            if unix <= now {
                Session::Expired
            } else {
                Session::Valid((unix - now) / 86_400)
            }
        }
    }
}

fn fxhash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3))
}

// ---------------- histórico do Code ----------------

pub struct ShareReport {
    pub copied: usize,
    pub already: usize,
    pub backup: Option<PathBuf>,
}

fn local_files(d: &Path) -> Vec<PathBuf> {
    fs::read_dir(d)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    let n = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    p.is_file() && n.starts_with("local_") && n.ends_with(".json")
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `<dados>\claude-code-sessions\<conta>\<org>` com mais sessões (desempate: mais recente).
fn best_sessions_dir(data: &Path) -> Option<PathBuf> {
    let mut cands = vec![];
    for acc in fs::read_dir(data.join("claude-code-sessions")).ok()?.flatten() {
        if let Ok(orgs) = fs::read_dir(acc.path()) {
            cands.extend(orgs.flatten().map(|o| o.path()).filter(|p| p.is_dir()));
        }
    }
    cands.into_iter().max_by_key(|d| {
        let m = fs::metadata(d).and_then(|m| m.modified()).ok();
        (local_files(d).len(), m)
    })
}

/// Copia para `to` as conversas do Code de `from` que `to` ainda não tem (nunca sobrescreve).
/// Faz backup dos descritores de `to` antes. A conta de destino precisa reiniciar.
pub fn share_history(from: &Path, to: &Path, to_name: &str) -> Result<ShareReport, String> {
    let src = best_sessions_dir(from).ok_or("A conta de origem ainda não tem histórico do Code.")?;
    let dst = best_sessions_dir(to).ok_or("A conta de destino ainda não tem pasta de sessões. Abra-a e faça login uma vez.")?;
    let src_files = local_files(&src);
    let missing: Vec<&PathBuf> = src_files.iter().filter(|f| !dst.join(f.file_name().unwrap()).exists()).collect();
    let already = src_files.len() - missing.len();
    if missing.is_empty() {
        return Ok(ShareReport { copied: 0, already, backup: None });
    }
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let slug: String = to_name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    let backup = config_path().parent().unwrap().join("backups").join(format!("{secs}-{slug}"));
    fs::create_dir_all(&backup).map_err(|e| e.to_string())?;
    for f in local_files(&dst) {
        fs::copy(&f, backup.join(f.file_name().unwrap())).map_err(|e| e.to_string())?;
    }
    for f in &missing {
        fs::copy(f, dst.join(f.file_name().unwrap())).map_err(|e| e.to_string())?;
    }
    Ok(ShareReport { copied: missing.len(), already, backup: Some(backup) })
}
