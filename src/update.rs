//! Self-update through the git checkout the app was built from.

use std::path::{Path, PathBuf};
use std::process::Command;

pub fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn git(args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").args(args).current_dir(repo()).output().map_err(|e| format!("git not available: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

pub fn version() -> String {
    let h = git(&["rev-parse", "--short", "HEAD"]).unwrap_or_default();
    if h.is_empty() { env!("CARGO_PKG_VERSION").to_string() } else { format!("{} ({h})", env!("CARGO_PKG_VERSION")) }
}

/// Number of commits waiting upstream.
pub fn check() -> Result<u32, String> {
    if !repo().join(".git").exists() {
        return Err("This copy isn't a git checkout, so it can't self-update.".into());
    }
    git(&["fetch", "--quiet"])?;
    let n = git(&["rev-list", "--count", "HEAD..@{u}"])?;
    n.parse().map_err(|_| "Could not read update count".to_string())
}

/// Pull, rebuild and install. Returns the path of the installed binary.
pub fn run() -> Result<PathBuf, String> {
    let script = repo().join("scripts/update.sh");
    let out = Command::new("bash").arg(script).current_dir(repo()).output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        let tail: Vec<&str> = err.lines().rev().take(6).collect();
        return Err(format!("Update failed:\n{}", tail.into_iter().rev().collect::<Vec<_>>().join("\n")));
    }
    let bin = dirs::home_dir().unwrap_or_default().join(".local/bin/kibitz");
    if Path::new(&bin).exists() { Ok(bin) } else { Err("Updated, but the installed binary was not found.".into()) }
}

pub fn relaunch(bin: &Path) {
    let _ = Command::new(bin).spawn();
}
