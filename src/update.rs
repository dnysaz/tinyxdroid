//! Pemeriksa & pemasang update mandiri dari GitHub Releases.
//!
//! `check_latest` membaca rilis terbaru repo lalu membandingkan tag-nya
//! dengan versi exe ini. `download_update` mengunduh aset `tinyxdroid.exe`
//! ke file sementara. `apply_and_restart` (Windows) menjalankan skrip
//! PowerShell yang menunggu proses ini keluar, menimpa exe lama, lalu
//! menjalankan exe baru — jadi pengguna tidak perlu uninstall.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;

use anyhow::{bail, Context, Result};
use serde::Deserialize;

use crate::report::Reporter;

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const LATEST_URL: &str = "https://api.github.com/repos/dnysaz/tinyxdroid/releases/latest";

/// Nama aset rilis untuk platform & arsitektur ini.
pub fn asset_name() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", "aarch64") => "tinyxdroid-macos-arm64.dmg",
        ("macos", _) => "tinyxdroid-macos-x64.dmg",
        _ => "tinyxdroid.exe",
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateInfo {
    /// Versi tanpa awalan `v`, mis. `0.3.2`.
    pub version: String,
    pub tag: String,
    pub url: String,
    pub size: u64,
    pub notes: String,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
}

/// Ubah `v0.3.2` / `0.3.2` menjadi `(0, 3, 2)`.
pub fn parse_version(s: &str) -> Option<(u64, u64, u64)> {
    let s = s.trim().trim_start_matches('v');
    let core = s.split(['-', '+']).next().unwrap_or(s);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

/// Apakah `latest` lebih baru daripada `current`?
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

/// Ambil rilis terbaru dari GitHub. `Ok(None)` berarti sudah versi terbaru.
pub fn check_latest() -> Result<Option<UpdateInfo>> {
    let agent = crate::bootstrap::http_agent();
    let resp = agent
        .get(LATEST_URL)
        .set("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| anyhow::anyhow!("failed to reach GitHub: {e}"))?;
    let body = resp
        .into_string()
        .context("could not read GitHub release response")?;
    let rel: Release =
        serde_json::from_str(&body).context("invalid GitHub release response")?;
    parse_release(rel)
}

fn parse_release(rel: Release) -> Result<Option<UpdateInfo>> {
    if !is_newer(&rel.tag_name, CURRENT_VERSION) {
        return Ok(None);
    }
    let asset_name = asset_name();
    let asset = rel
        .assets
        .iter()
        .find(|a| a.name == asset_name)
        .with_context(|| format!("release {} has no {} asset", rel.tag_name, asset_name))?;
    Ok(Some(UpdateInfo {
        version: rel.tag_name.trim_start_matches('v').to_string(),
        tag: rel.tag_name,
        url: asset.browser_download_url.clone(),
        size: asset.size,
        notes: rel.body.unwrap_or_default(),
    }))
}

/// Unduh exe baru ke `dest` dengan progress.
pub fn download_update(info: &UpdateInfo, dest: &Path, reporter: &Reporter) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let _ = fs::remove_file(dest);

    let agent = crate::bootstrap::http_agent();
    let resp = agent
        .get(&info.url)
        .call()
        .map_err(|e| anyhow::anyhow!("failed to download update {}: {e}", info.tag))?;
    let total = if info.size > 0 {
        info.size
    } else {
        resp.header("Content-Length")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    reporter.progress(format!("Downloading update {}", info.tag), 0, total);

    let mut reader = resp.into_reader();
    let mut file = File::create(dest)
        .with_context(|| format!("could not create {}", dest.display()))?;
    let mut buf = vec![0u8; 256 * 1024];
    let mut done = 0u64;
    loop {
        let n = reader
            .read(&mut buf)
            .context("connection lost while downloading the update")?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])?;
        done += n as u64;
        reporter.progress(format!("Downloading update {}", info.tag), done, total);
    }
    file.flush()?;
    drop(file);

    let got = fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
    if got < 1_000_000 || (total > 0 && got != total) {
        let _ = fs::remove_file(dest);
        bail!(
            "update download is incomplete: got {} bytes, expected {} bytes",
            got,
            total
        );
    }
    Ok(())
}

/// Nama file sementara untuk hasil unduhan update.
pub fn staged_path(target_exe: &Path) -> std::path::PathBuf {
    #[cfg(target_os = "macos")]
    {
        let _ = target_exe;
        std::env::temp_dir().join(format!("tinyxdroid-update-{}.dmg", std::process::id()))
    }
    #[cfg(not(target_os = "macos"))]
    {
        target_exe.with_file_name("tinyxdroid-update.exe")
    }
}

/// Ganti exe yang sedang berjalan dengan file hasil unduhan lalu jalankan
/// ulang. Di Windows, proses yang sedang berjalan tidak bisa ditimpa, jadi
/// skrip PowerShell menunggu PID ini selesai lebih dulu.
pub fn apply_and_restart(staged: &Path, target_exe: &Path) -> Result<()> {
    #[cfg(windows)]
    {
        let ps = format!(
            "$ErrorActionPreference = 'Stop'; \
             Wait-Process -Id {} -ErrorAction SilentlyContinue; \
             Start-Sleep -Milliseconds 500; \
             Copy-Item -LiteralPath {} -Destination {} -Force; \
             Remove-Item -LiteralPath {} -Force -ErrorAction SilentlyContinue; \
             Start-Process -FilePath {}",
            std::process::id(),
            ps_quote(&staged.display().to_string()),
            ps_quote(&target_exe.display().to_string()),
            ps_quote(&staged.display().to_string()),
            ps_quote(&target_exe.display().to_string()),
        );
        let mut cmd = crate::util::hidden_command("powershell.exe");
        cmd.args([
            "-NoProfile",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &ps,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        cmd.spawn()
            .context("could not start the update helper")?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::unix::fs::PermissionsExt;

        let app = crate::install::app_bundle_for(target_exe)
            .context("TinyXDroid is not running from a .app bundle; download the DMG from GitHub Releases")?;
        if app.to_string_lossy().starts_with("/Volumes/") {
            bail!("Move TinyXDroid.app to Applications before updating");
        }
        let script_path = std::env::temp_dir()
            .join(format!("tinyxdroid-update-{}.sh", std::process::id()));
        let script = format!(
            r#"#!/bin/sh
while kill -0 {pid} 2>/dev/null; do sleep 0.5; done
MNT=""
for i in 1 2 3 4 5; do
  MNT=$(hdiutil attach -nobrowse -noautoopen -readonly {dmg} 2>/dev/null | awk -F '\t' 'END {{print $NF}}')
  [ -n "$MNT" ] && [ -d "$MNT/TinyXDroid.app" ] && break
  sleep 1
done
if [ -n "$MNT" ] && [ -d "$MNT/TinyXDroid.app" ]; then
  OLD={app}.old
  rm -rf "$OLD"
  if mv {app} "$OLD" 2>/dev/null; then
    if ditto "$MNT/TinyXDroid.app" {app}; then
      rm -rf "$OLD"
    else
      rm -rf {app}
      mv "$OLD" {app}
    fi
  else
    ditto "$MNT/TinyXDroid.app" {app} 2>/dev/null
  fi
  hdiutil detach "$MNT" -quiet >/dev/null 2>&1 || true
fi
rm -f {dmg} {script}
open {app}
"#,
            pid = std::process::id(),
            dmg = sh_quote(&staged.to_string_lossy()),
            app = sh_quote(&app.to_string_lossy()),
            script = sh_quote(&script_path.to_string_lossy()),
        );
        fs::write(&script_path, script)
            .with_context(|| format!("could not write {}", script_path.display()))?;
        let mut perms = fs::metadata(&script_path)?.permissions();
        perms.set_mode(0o700);
        fs::set_permissions(&script_path, perms)?;
        std::process::Command::new("/bin/sh")
            .arg(&script_path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .context("could not start the update helper")?;
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (staged, target_exe);
        bail!("self-update is only supported on Windows and macOS")
    }
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[allow(dead_code)]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_parse_and_compare() {
        assert_eq!(parse_version("v0.3.1"), Some((0, 3, 1)));
        assert_eq!(parse_version("0.10.0"), Some((0, 10, 0)));
        assert!(is_newer("v0.3.2", "0.3.1"));
        assert!(is_newer("v0.4.0", "0.3.9"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.3.1", "0.3.1"));
        assert!(!is_newer("v0.3.0", "0.3.1"));
        assert!(!is_newer("not-a-version", "0.3.1"));
    }

    #[test]
    fn release_without_asset_is_rejected() {
        let rel = Release {
            tag_name: "v9.9.9".into(),
            body: None,
            assets: vec![],
        };
        assert!(parse_release(rel).is_err());
    }

    #[test]
    fn asset_name_is_platform_specific() {
        let name = asset_name();
        if cfg!(target_os = "macos") {
            assert!(name.ends_with(".dmg"));
        } else {
            assert_eq!(name, "tinyxdroid.exe");
        }
    }

    #[test]
    fn sh_quote_escapes_single_quotes() {
        assert_eq!(
            sh_quote("/Applications/TinyXDroid.app"),
            "'/Applications/TinyXDroid.app'"
        );
        assert_eq!(sh_quote("it's.app"), "'it'\\''s.app'");
    }

    #[test]
    fn ps_quote_escapes_single_quotes() {
        assert_eq!(ps_quote("C:\\it's\\a.exe"), "'C:\\it''s\\a.exe'");
    }
}
