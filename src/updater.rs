//! Atualização automática via GitHub Releases.

use std::{env, fs, io, path::PathBuf, process::Command, time::Duration};

const REPO: &str = "victorcarmo2003/ClaudeAccounts";
const ASSET: &str = "claude-accounts.exe";
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
}

fn parse(v: &str) -> Vec<u64> {
    v.trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(20))
        .user_agent(&format!("claude-accounts/{CURRENT}"))
        .build()
}

/// Consulta a última release. `Ok(None)` = já está na versão mais recente.
pub fn check() -> Result<Option<UpdateInfo>, String> {
    let r: serde_json::Value = agent()
        .get(&format!("https://api.github.com/repos/{REPO}/releases/latest"))
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("Não consegui verificar atualizações: {e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;
    let tag = r["tag_name"].as_str().unwrap_or_default().to_string();
    if parse(&tag) <= parse(CURRENT) {
        return Ok(None);
    }
    let url = r["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == ASSET))
        .and_then(|x| x["browser_download_url"].as_str())
        .ok_or("A release nova não tem o arquivo do aplicativo.")?
        .to_string();
    Ok(Some(UpdateInfo { version: tag.trim_start_matches('v').to_string(), url }))
}

fn exe_path() -> Result<PathBuf, String> {
    env::current_exe().map_err(|e| e.to_string())
}

/// Remove o .exe antigo deixado por uma atualização anterior.
pub fn cleanup_old() {
    if let Ok(exe) = exe_path() {
        let _ = fs::remove_file(exe.with_extension("exe.old"));
    }
}

/// Baixa o novo .exe, troca o arquivo atual (o Windows permite renomear um .exe em uso),
/// abre a versão nova e encerra esta. Só funciona se a pasta do app for gravável (instalação por usuário).
pub fn download_and_restart(info: &UpdateInfo) -> Result<(), String> {
    let exe = exe_path()?;
    let new = exe.with_extension("exe.new");
    let old = exe.with_extension("exe.old");
    let resp = agent().get(&info.url).call().map_err(|e| format!("Falha no download: {e}"))?;
    {
        let mut f = fs::File::create(&new).map_err(|e| format!("Sem permissão para gravar em {}: {e}", new.display()))?;
        io::copy(&mut resp.into_reader(), &mut f).map_err(|e| e.to_string())?;
    }
    let bytes = fs::read(&new).map_err(|e| e.to_string())?;
    if bytes.len() < 1_000_000 || &bytes[..2] != b"MZ" {
        let _ = fs::remove_file(&new);
        return Err("O arquivo baixado não parece um executável válido.".into());
    }
    let _ = fs::remove_file(&old);
    fs::rename(&exe, &old).map_err(|e| format!("Não consegui substituir o app: {e}"))?;
    if let Err(e) = fs::rename(&new, &exe) {
        let _ = fs::rename(&old, &exe);
        return Err(format!("Não consegui instalar a atualização: {e}"));
    }
    Command::new(&exe).spawn().map_err(|e| e.to_string())?;
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    #[test]
    fn version_compare() {
        assert!(super::parse("v0.1.2") > super::parse("0.1.1"));
        assert!(super::parse("0.2.0") > super::parse("0.1.9"));
        assert!(super::parse("v0.1.1") <= super::parse("0.1.1"));
    }

    /// Usa a rede: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn check_reaches_github() {
        assert!(super::check().is_ok());
    }
}
