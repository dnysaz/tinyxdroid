//! Installer / uninstaller TinyXDroid.
//!
//! Windows: menyalin `tinyxdroid.exe` ke `%LOCALAPPDATA%\Programs\TinyXDroid`,
//! membuat shortcut Desktop + Start Menu, mendaftarkan asosiasi `.apk`, dan
//! menulis entri Uninstall di HKCU.
//!
//! macOS: aplikasi dipasang dengan men-drag `TinyXDroid.app` dari DMG ke
//! Applications. Modul ini menyediakan lokasi app bundle, versi terpasang, dan
//! uninstaller.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstallOptions {
    pub desktop_shortcut: bool,
    pub start_menu_shortcut: bool,
    pub file_association: bool,
}

impl Default for InstallOptions {
    fn default() -> Self {
        Self {
            desktop_shortcut: true,
            start_menu_shortcut: true,
            file_association: true,
        }
    }
}

/// Folder instalasi aplikasi (terpisah dari folder runtime/data).
pub fn install_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            if !local.is_empty() {
                return PathBuf::from(local).join("Programs").join("TinyXDroid");
            }
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            if !profile.is_empty() {
                return PathBuf::from(profile)
                    .join("AppData")
                    .join("Local")
                    .join("Programs")
                    .join("TinyXDroid");
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(app) = current_app_bundle() {
            return app;
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Applications")
                .join("TinyXDroid.app");
        }
    }
    std::env::temp_dir().join("tinyxdroid-app")
}

pub fn install_exe() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        return install_dir()
            .join("Contents")
            .join("MacOS")
            .join("tinyxdroid");
    }
    #[cfg(not(target_os = "macos"))]
    {
        install_dir().join(crate::paths::exe_name("tinyxdroid"))
    }
}

/// Cari bundel `.app` yang memuat executable ini (macOS).
#[cfg(target_os = "macos")]
pub fn current_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    app_bundle_for(&exe)
}

#[cfg(target_os = "macos")]
pub fn app_bundle_for(exe: &Path) -> Option<PathBuf> {
    exe.ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_path_buf)
}

fn normalize_path(p: &Path) -> String {
    #[cfg(windows)]
    {
        return p
            .to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase();
    }
    #[cfg(not(windows))]
    {
        p.to_string_lossy()
            .trim_end_matches(std::path::MAIN_SEPARATOR)
            .to_string()
    }
}

#[allow(dead_code)]
fn same_path(a: &Path, b: &Path) -> bool {
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return ca == cb;
    }
    normalize_path(a) == normalize_path(b)
}

#[allow(dead_code)]
fn is_path_inside(child: &Path, dir: &Path) -> bool {
    let child = normalize_path(child);
    let sep = std::path::MAIN_SEPARATOR;
    let mut dir = normalize_path(dir);
    if !dir.ends_with(sep) {
        dir.push(sep);
    }
    child.starts_with(&dir)
}

/// Apakah executable yang sedang berjalan sudah terpasang?
/// Di macOS, DMG adalah installer: aplikasi yang dijalankan dari
/// `TinyXDroid.app` langsung dianggap terpasang (tanpa wizard Windows).
#[cfg(target_os = "macos")]
pub fn is_install_path(_exe: &Path) -> bool {
    true
}

#[cfg(not(target_os = "macos"))]
pub fn is_install_path(exe: &Path) -> bool {
    same_path(exe, &install_exe())
}

pub fn is_installed() -> bool {
    #[cfg(target_os = "macos")]
    {
        current_app_bundle().is_some() && install_exe().is_file()
    }
    #[cfg(not(target_os = "macos"))]
    {
        install_exe().is_file()
    }
}

#[cfg(target_os = "macos")]
fn plist_value(xml: &str, key: &str) -> Option<String> {
    let marker = format!("<key>{key}</key>");
    let rest = xml.split(&marker).nth(1)?;
    let start = rest.find("<string>")? + "<string>".len();
    let end = start + rest[start..].find("</string>")?;
    Some(rest[start..end].trim().to_string())
}

pub fn installed_version() -> Option<String> {
    #[cfg(windows)]
    {
        use winreg::enums::HKEY_CURRENT_USER;
        use winreg::RegKey;
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        hkcu.open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\TinyXDroid")
            .ok()?
            .get_value::<String, _>("DisplayVersion")
            .ok()
    }
    #[cfg(target_os = "macos")]
    {
        let plist = install_dir().join("Contents").join("Info.plist");
        let xml = std::fs::read_to_string(plist).ok()?;
        plist_value(&xml, "CFBundleShortVersionString")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

#[allow(dead_code)]
pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(windows)]
fn powershell_exe() -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    let p = root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    if p.is_file() {
        p
    } else {
        PathBuf::from("powershell.exe")
    }
}

#[cfg(windows)]
fn run_powershell(script: &str) -> Result<()> {
    use anyhow::Context;
    let out = crate::util::hidden_command(powershell_exe())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            script,
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .context("failed to run PowerShell")?;
    if !out.status.success() {
        bail!(
            "PowerShell failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(windows)]
fn create_shortcuts(target: &Path, opts: &InstallOptions) -> Result<()> {
    if !opts.desktop_shortcut && !opts.start_menu_shortcut {
        return Ok(());
    }
    let workdir = target.parent().unwrap_or_else(|| Path::new(""));
    let target_s = target.to_string_lossy();
    let workdir_s = workdir.to_string_lossy();
    let icon_s = format!("{},0", target.display());
    let mut script = String::from(
        "$ErrorActionPreference='Stop'; \
         $ws=New-Object -ComObject WScript.Shell; ",
    );
    let make = |folder: &str| {
        format!(
            "$s=$ws.CreateShortcut((Join-Path ([Environment]::GetFolderPath({folder})) 'TinyXDroid.lnk')); \
             $s.TargetPath={target}; $s.WorkingDirectory={workdir}; \
             $s.Description='TinyXDroid'; $s.IconLocation={icon}; $s.Save(); ",
            target = ps_quote(&target_s),
            workdir = ps_quote(&workdir_s),
            icon = ps_quote(&icon_s),
        )
    };
    if opts.desktop_shortcut {
        script.push_str(&make("'Desktop'"));
    }
    if opts.start_menu_shortcut {
        script.push_str(&make("'Programs'"));
    }
    run_powershell(&script)
}

#[cfg(windows)]
fn remove_shortcuts() {
    let script = "\
        $paths=@((Join-Path ([Environment]::GetFolderPath('Desktop')) 'TinyXDroid.lnk'), \
        (Join-Path ([Environment]::GetFolderPath('Programs')) 'TinyXDroid.lnk')); \
        foreach($p in $paths){ if(Test-Path -LiteralPath $p){ Remove-Item -LiteralPath $p -Force -ErrorAction SilentlyContinue } }";
    let _ = run_powershell(script);
}

#[cfg(windows)]
fn write_uninstall_registry(target: &Path) -> Result<()> {
    use anyhow::Context;
    use winreg::enums::*;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (key, _) = hkcu
        .create_subkey(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\TinyXDroid")
        .context("failed to write the Uninstall registry entry")?;
    let target_s = target.to_string_lossy().to_string();
    let dir_s = target
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let size_kb = std::fs::metadata(target)
        .map(|m| (m.len() / 1024).max(1) as u32)
        .unwrap_or(1);

    key.set_value("DisplayName", &"TinyXDroid")?;
    key.set_value("DisplayVersion", &env!("CARGO_PKG_VERSION"))?;
    key.set_value("Publisher", &"TinyXDroid")?;
    key.set_value("InstallLocation", &dir_s)?;
    key.set_value("DisplayIcon", &format!("\"{target_s}\",0"))?;
    key.set_value("UninstallString", &format!("\"{target_s}\" --uninstall"))?;
    key.set_value("URLInfoAbout", &"https://github.com/dnysaz/tinyxdroid")?;
    key.set_value("EstimatedSize", &size_kb)?;
    key.set_value("NoModify", &1u32)?;
    key.set_value("NoRepair", &1u32)?;
    Ok(())
}

#[cfg(windows)]
fn remove_uninstall_registry() {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let _ = hkcu.delete_subkey_all(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\TinyXDroid");
}

#[allow(dead_code)]
fn remove_dir_all_retry(dir: &Path) -> Result<()> {
    use std::time::Duration;
    let mut last_err = None;
    for attempt in 0..12 {
        if !dir.exists() {
            return Ok(());
        }
        match std::fs::remove_dir_all(dir) {
            Ok(()) => return Ok(()),
            Err(_) if !dir.exists() => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 11 {
                    std::thread::sleep(Duration::from_millis(300));
                }
            }
        }
    }
    Err(last_err
        .map(anyhow::Error::from)
        .unwrap_or_else(|| anyhow::anyhow!("failed to remove {}", dir.display())))
    .with_context(|| format!("failed to remove {}", dir.display()))
}

#[cfg(windows)]
fn schedule_remove_install_dir(dir: &Path) -> Result<()> {
    use anyhow::Context;
    let script = format!(
        "Wait-Process -Id {pid} -ErrorAction SilentlyContinue; \
         Start-Sleep -Milliseconds 350; \
         Remove-Item -LiteralPath {dir} -Recurse -Force -ErrorAction SilentlyContinue",
        pid = std::process::id(),
        dir = ps_quote(&dir.to_string_lossy()),
    );
    crate::util::hidden_command(powershell_exe())
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-WindowStyle",
            "Hidden",
            "-Command",
            &script,
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("failed to schedule cleanup of the installation folder")?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

#[cfg(target_os = "macos")]
fn schedule_remove_bundle(dir: &Path) -> Result<()> {
    let script = format!(
        "while kill -0 {pid} 2>/dev/null; do sleep 0.2; done; rm -rf {dir}",
        pid = std::process::id(),
        dir = sh_quote(&dir.to_string_lossy()),
    );
    std::process::Command::new("/bin/sh")
        .arg("-c")
        .arg(&script)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .context("failed to schedule removal of the application bundle")?;
    Ok(())
}

/// Pasang / perbarui TinyXDroid dari `source_exe` ke folder instalasi.
pub fn install(source_exe: &Path, opts: InstallOptions) -> Result<PathBuf> {
    #[cfg(windows)]
    {
        use anyhow::Context;
        let dir = install_dir();
        let target = install_exe();
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("failed to create folder {}", dir.display()))?;

        if !same_path(source_exe, &target) {
            let tmp = dir.join("tinyxdroid.exe.new");
            let _ = std::fs::remove_file(&tmp);
            std::fs::copy(source_exe, &tmp)
                .with_context(|| format!("failed to copy {} to {}", source_exe.display(), tmp.display()))?;
            if target.exists() {
                std::fs::remove_file(&target).with_context(|| {
                    format!(
                        "failed to replace {} — close the running TinyXDroid instance and try again",
                        target.display()
                    )
                })?;
            }
            std::fs::rename(&tmp, &target)
                .with_context(|| format!("failed to install {}", target.display()))?;
        }

        create_shortcuts(&target, &opts)?;
        if opts.file_association {
            crate::fileassoc::register_exe(&target)?;
        }
        write_uninstall_registry(&target)?;
        Ok(target)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (source_exe, opts);
        bail!("On macOS, install TinyXDroid by dragging TinyXDroid.app from the DMG to Applications.")
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (source_exe, opts);
        bail!("the installer is only available when TinyXDroid runs on Windows or macOS")
    }
}

/// Hapus instalasi TinyXDroid (shortcut, registry, opsional runtime/data).
pub fn uninstall(paths: &crate::paths::Paths, remove_runtime: bool) -> Result<()> {
    #[cfg(windows)]
    {
        use anyhow::Context;
        let silent = crate::report::Reporter::new(|_| {});
        crate::bootstrap::stop_runtime_processes(paths, &silent);

        if remove_runtime && paths.root.exists() {
            remove_dir_all_retry(&paths.root).with_context(|| {
                format!(
                    "failed to remove runtime data in {} — close apps/the emulator and try again",
                    paths.root.display()
                )
            })?;
        }

        remove_shortcuts();
        crate::fileassoc::unregister();
        remove_uninstall_registry();

        let dir = install_dir();
        if dir.exists() {
            let running_inside = std::env::current_exe()
                .map(|c| is_path_inside(&c, &dir))
                .unwrap_or(false);
            if running_inside {
                schedule_remove_install_dir(&dir)?;
            } else {
                remove_dir_all_retry(&dir)?;
            }
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let silent = crate::report::Reporter::new(|_| {});
        crate::bootstrap::stop_runtime_processes(paths, &silent);

        if remove_runtime && paths.root.exists() {
            remove_dir_all_retry(&paths.root).with_context(|| {
                format!(
                    "failed to remove runtime data in {} — close apps/the emulator and try again",
                    paths.root.display()
                )
            })?;
        }

        crate::fileassoc::unregister();

        if let Some(app) = current_app_bundle() {
            if !app.to_string_lossy().starts_with("/Volumes/") && app.exists() {
                schedule_remove_bundle(&app)?;
            }
        }
        Ok(())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (paths, remove_runtime);
        bail!("the uninstaller is only available when TinyXDroid runs on Windows or macOS")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps_quote_escapes_single_quotes() {
        assert_eq!(ps_quote(r"C:\Users\O'Neil\TinyXDroid"), "'C:\\Users\\O''Neil\\TinyXDroid'");
    }

    #[test]
    fn install_options_default_checks_shortcuts() {
        let o = InstallOptions::default();
        assert!(o.desktop_shortcut && o.start_menu_shortcut && o.file_association);
    }
}
