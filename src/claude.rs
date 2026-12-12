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
    /// Histórico a puxar assim que a conta tiver feito login (a pasta de sessões só existe depois).
    #[serde(default)]
    pub pending: Option<Pending>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Pending {
    /// 1 = Fork (copiar), 2 = Sync (junction).
    pub mode: u8,
    /// `profile_key` da conta de origem.
    pub from: String,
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
                    out.push(Profile { name: rest.to_string(), email: String::new(), dir: Some(e.path().to_string_lossy().into_owned()), pending: None });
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
        let mut profiles = vec![Profile { name: "Padrão".into(), email: String::new(), dir: None, pending: None }];
        profiles.extend(scan_existing());
        // Exemplo pronto para quem está começando: AppData\Claude-Work.
        if !profiles.iter().any(|p| p.name.eq_ignore_ascii_case("work")) {
            let d = default_dir_for("Work");
            if fs::create_dir_all(&d).is_ok() {
                profiles.push(Profile { name: "Work".into(), email: String::new(), dir: Some(d), pending: None });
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

#[allow(dead_code)]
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

/// Todas as pastas `<dados>\claude-code-sessions\<conta>\<org>`.
fn sessions_dirs(data: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    if let Ok(rd) = fs::read_dir(data.join("claude-code-sessions")) {
        for acc in rd.flatten() {
            if let Ok(orgs) = fs::read_dir(acc.path()) {
                v.extend(orgs.flatten().map(|o| o.path()).filter(|p| p.is_dir()));
            }
        }
    }
    v
}

/// A conta já tem pasta de sessões do Code (existe depois do primeiro login)?
pub fn has_sessions(data: &Path) -> bool {
    best_sessions_dir(data).is_some()
}

/// A pasta com mais sessões (desempate: mais recente).
fn best_sessions_dir(data: &Path) -> Option<PathBuf> {
    sessions_dirs(data).into_iter().max_by_key(|d| {
        let m = fs::metadata(d).and_then(|m| m.modified()).ok();
        (local_files(d).len(), m)
    })
}

/// Copia para `to` as conversas do Code de `from` que `to` ainda não tem (nunca sobrescreve).
/// Faz backup dos descritores de `to` antes. A conta de destino precisa reiniciar.
pub fn share_history(from: &Path, to: &Path, to_name: &str, step: &mut dyn FnMut(&str)) -> Result<ShareReport, String> {
    step("Localizando históricos");
    let src = best_sessions_dir(from).ok_or("A conta de origem ainda não tem histórico do Code.")?;
    let dst = best_sessions_dir(to).ok_or("A conta de destino ainda não tem pasta de sessões. Abra-a e faça login uma vez.")?;
    step("Comparando conversas");
    let src_files = local_files(&src);
    let missing: Vec<&PathBuf> = src_files.iter().filter(|f| !dst.join(f.file_name().unwrap()).exists()).collect();
    let already = src_files.len() - missing.len();
    if missing.is_empty() {
        return Ok(ShareReport { copied: 0, already, backup: None });
    }
    step("Fazendo backup");
    let backup = backup_dir(to_name, "fork");
    fs::create_dir_all(&backup).map_err(|e| e.to_string())?;
    for f in local_files(&dst) {
        fs::copy(&f, backup.join(f.file_name().unwrap())).map_err(|e| e.to_string())?;
    }
    step("Copiando conversas");
    for f in &missing {
        fs::copy(f, dst.join(f.file_name().unwrap())).map_err(|e| e.to_string())?;
    }
    step("Verificando integridade");
    for f in &missing {
        let d = dst.join(f.file_name().unwrap());
        let ok = fs::metadata(&d).map(|m| m.len()).ok() == fs::metadata(f).map(|m| m.len()).ok();
        if !ok {
            return Err(format!("Arquivo copiado com tamanho diferente: {}", d.display()));
        }
    }
    Ok(ShareReport { copied: missing.len(), already, backup: Some(backup) })
}

// ---------------- pasta de sessões compartilhada (junction) ----------------

/// No Windows, `is_symlink` também vale para junctions.
fn is_junction(p: &Path) -> bool {
    fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(false)
}

/// Esta conta usa a pasta de sessões de outra via junction?
pub fn is_linked(data: &Path) -> bool {
    sessions_dirs(data).iter().any(|d| is_junction(d))
}

fn copy_dir_all(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)?.flatten() {
        let t = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir_all(&e.path(), &t)?;
        } else {
            fs::copy(e.path(), t)?;
        }
    }
    Ok(())
}

fn backup_dir(name: &str, tag: &str) -> PathBuf {
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let slug: String = name.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    config_path().parent().unwrap().join("backups").join(format!("{secs}-{tag}-{slug}"))
}

fn mklink_junction(link: &Path, target: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let out = Command::new("cmd")
        .raw_arg(format!("/C mklink /J \"{}\" \"{}\"", link.display(), target.display()))
        .creation_flags(0x0800_0000) // sem janela de console
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}

/// Faz a conta `to` usar a MESMA pasta de sessões da conta `from` (junction).
/// Antes: backup completo da pasta de `to` e mescla do que só ela tinha. Feche as duas contas.
pub fn link_history(from: &Path, to: &Path, to_name: &str, step: &mut dyn FnMut(&str)) -> Result<String, String> {
    step("Localizando históricos");
    let src = best_sessions_dir(from).ok_or("A conta escolhida ainda não tem pasta de sessões do Code.")?;
    let dst = best_sessions_dir(to).ok_or("Esta conta ainda não tem pasta de sessões. Abra-a e faça login uma vez.")?;
    if is_junction(&dst) {
        return Err("Esta conta já usa uma pasta compartilhada. Desfaça o sync antes.".into());
    }
    if is_junction(&src) {
        return Err("A conta escolhida já usa a pasta de outra. Desfaça o sync dela antes.".into());
    }
    step("Fazendo backup");
    let backup = backup_dir(to_name, "link");
    copy_dir_all(&dst, &backup).map_err(|e| format!("Falha no backup: {e}"))?;
    step("Mesclando históricos");
    let mut merged = 0;
    for f in local_files(&dst) {
        let t = src.join(f.file_name().unwrap());
        if !t.exists() && fs::copy(&f, &t).is_ok() {
            merged += 1;
        }
    }
    step("Criando junction");
    fs::remove_dir_all(&dst).map_err(|e| format!("Não consegui trocar a pasta (conta aberta?): {e}"))?;
    if let Err(e) = mklink_junction(&dst, &src) {
        let _ = copy_dir_all(&backup, &dst); // desfaz
        return Err(format!("Não consegui criar o sync: {e}"));
    }
    step("Verificando integridade");
    let same = fs::read_link(&dst).map(|t| norm(&t.to_string_lossy()) == norm(&src.to_string_lossy())).unwrap_or(false);
    if !is_junction(&dst) || !same || local_files(&dst).len() != local_files(&src).len() {
        return Err("A verificação falhou: o link não ficou como esperado. Restaure pelo backup se precisar.".into());
    }
    Ok(format!(
        "Pronto: {to_name} agora usa a mesma pasta de sessões ({merged} conversa(s) exclusivas dela foram mescladas). Backup: {}. Reinicie a conta.",
        backup.display()
    ))
}

/// Desfaz a junction: remove o link e deixa uma cópia real das conversas na conta.
pub fn unlink_history(data: &Path, step: &mut dyn FnMut(&str)) -> Result<String, String> {
    step("Removendo junction");
    let link = sessions_dirs(data).into_iter().find(|d| is_junction(d)).ok_or("Esta conta não está usando pasta compartilhada.")?;
    let target = fs::read_link(&link).map_err(|e| e.to_string())?;
    fs::remove_dir(&link).map_err(|e| format!("Não consegui desfazer o sync (conta aberta?): {e}"))?;
    step("Restaurando conversas");
    fs::create_dir_all(&link).map_err(|e| e.to_string())?;
    let mut n = 0;
    for f in local_files(&target) {
        if fs::copy(&f, link.join(f.file_name().unwrap())).is_ok() {
            n += 1;
        }
    }
    step("Verificando integridade");
    if is_junction(&link) || local_files(&link).len() != local_files(&target).len() || n == 0 && !local_files(&target).is_empty() {
        return Err("A verificação falhou ao restaurar as conversas.".into());
    }
    Ok(format!("Sync desfeito. {n} conversa(s) copiadas de volta para esta conta. Reinicie a conta."))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(root: &Path, name: &str, files: &[&str]) -> PathBuf {
        let d = root.join(name);
        let s = d.join("claude-code-sessions").join("acc").join("org");
        fs::create_dir_all(&s).unwrap();
        for f in files {
            fs::write(s.join(f), "{}").unwrap();
        }
        d
    }

    #[test]
    fn fork_then_sync_roundtrip() {
        let root = env::temp_dir().join(format!("ca-test-{}", std::process::id()));
        let a = mk(&root, "a", &["local_1.json", "local_2.json"]);
        let b = mk(&root, "b", &["local_3.json"]);

        // fork a -> b: copia só o que falta
        let r = share_history(&a, &b, "b-test", &mut |_| {}).unwrap();
        assert_eq!(r.copied, 2);
        assert_eq!(share_history(&a, &b, "b-test", &mut |_| {}).unwrap().copied, 0);

        // sync: b passa a usar a pasta de a (mescla local_3 em a)
        link_history(&a, &b, "b-test", &mut |_| {}).unwrap();
        assert!(is_linked(&b) && !is_linked(&a));
        let sa = best_sessions_dir(&a).unwrap();
        assert!(sa.join("local_3.json").exists());
        // escrita em a aparece em b
        fs::write(sa.join("local_9.json"), "{}").unwrap();
        assert!(best_sessions_dir(&b).unwrap().join("local_9.json").exists());

        // desfaz: b volta a ter pasta real com as conversas
        unlink_history(&b, &mut |_| {}).unwrap();
        assert!(!is_linked(&b));
        assert!(best_sessions_dir(&b).unwrap().join("local_9.json").exists());
        assert!(sa.join("local_9.json").exists());
        let _ = fs::remove_dir_all(&root);
    }
}
