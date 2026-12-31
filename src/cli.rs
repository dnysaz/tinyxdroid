//! Parsing argumen command line.
//!
//! Aturan:
//! - tanpa argumen → GUI
//! - `tinyxdroid.exe path\app.apk` → GUI + langsung buka APK (dipakai "Open with")
//! - `tinyxdroid.exe run app.apk` → mode headless (CLI)
//! - `tinyxdroid.exe setup|register|status` → perintah CLI

use std::ffi::OsString;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Buka GUI; jika `apk` ada, langsung jalankan APK tersebut.
    Gui { apk: Option<PathBuf> },
    /// Headless: pastikan runtime, install + launch APK.
    Run { apk: PathBuf },
    /// Headless: unduh runtime + siapkan AVD + registrasi asosiasi.
    Setup,
    /// Headless: registrasi asosiasi `.apk` saja.
    Register,
    /// Headless: tampilkan status.
    Status,
    /// Hapus instalasi TinyXDroid (shortcut, registry, opsional runtime).
    Uninstall,
    Help,
    Version,
}

pub const HELP: &str = "\
TinyXDroid — run Android apps (.apk) on Windows and macOS

USAGE:
    tinyxdroid [FILE.apk]        Open the GUI (shows the installer first if not installed yet).
    tinyxdroid run FILE.apk      Headless mode: prepare runtime, install, then launch the APK.
    tinyxdroid setup             Download & install runtime (~3 GB), prepare the AVD, register .apk association.
    tinyxdroid register          Register TinyXDroid in the 'Open with' menu for .apk files.
    tinyxdroid status            Show runtime & emulator status.
    tinyxdroid --uninstall       Uninstall TinyXDroid (shortcuts, registry, optional runtime).
    tinyxdroid --version         Show version.
    tinyxdroid --help            Show this help.

NOTES:
    - Runtime is stored in %LOCALAPPDATA%\\TinyXDroid (Windows) or
      ~/Library/Application Support/TinyXDroid (macOS); override with TINYXDROID_HOME.
    - Right-click an .apk file → Open with → TinyXDroid, then check 'Always use this app'.
";

pub fn parse_args<I>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = OsString>,
{
    let mut it = args.into_iter();
    let _exe = it.next();
    let rest: Vec<OsString> = it.collect();
    if rest.is_empty() {
        return Ok(Command::Gui { apk: None });
    }

    let first = rest[0].to_string_lossy();
    let lower = first.to_ascii_lowercase();

    match lower.as_str() {
        "-h" | "--help" | "help" => return Ok(Command::Help),
        "-v" | "-V" | "--version" | "version" => return Ok(Command::Version),
        "setup" | "install-runtime" => return Ok(Command::Setup),
        "register" => return Ok(Command::Register),
        "status" => return Ok(Command::Status),
        "--uninstall" | "uninstall" => return Ok(Command::Uninstall),
        "run" | "open" | "--headless" => {
            let Some(apk) = rest.get(1) else {
                return Err(format!("command '{first}' requires an .apk file path"));
            };
            if rest.len() > 2 {
                return Err("too many arguments (only one APK is supported)".to_string());
            }
            return Ok(Command::Run {
                apk: PathBuf::from(apk),
            });
        }
        _ => {}
    }

    if first.starts_with('-') {
        return Err(format!("unknown option: {first}"));
    }
    if rest.len() > 1 {
        return Err("too many arguments (only one APK is supported)".to_string());
    }
    Ok(Command::Gui {
        apk: Some(PathBuf::from(&rest[0])),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Command, String> {
        let mut all = vec!["tinyxdroid.exe".to_string()];
        all.extend(args.iter().map(|s| s.to_string()));
        parse_args(all.into_iter().map(OsString::from))
    }

    #[test]
    fn no_args_opens_gui() {
        assert_eq!(parse(&[]).unwrap(), Command::Gui { apk: None });
    }

    #[test]
    fn apk_path_opens_gui_with_apk() {
        assert_eq!(
            parse(&["C:\\Downloads\\app.apk"]).unwrap(),
            Command::Gui {
                apk: Some(PathBuf::from("C:\\Downloads\\app.apk"))
            }
        );
    }

    #[test]
    fn subcommands() {
        assert_eq!(parse(&["setup"]).unwrap(), Command::Setup);
        assert_eq!(parse(&["register"]).unwrap(), Command::Register);
        assert_eq!(parse(&["status"]).unwrap(), Command::Status);
        assert_eq!(parse(&["--uninstall"]).unwrap(), Command::Uninstall);
        assert_eq!(parse(&["uninstall"]).unwrap(), Command::Uninstall);
        assert_eq!(parse(&["--help"]).unwrap(), Command::Help);
        assert_eq!(parse(&["--version"]).unwrap(), Command::Version);
        assert_eq!(
            parse(&["run", "/tmp/a.apk"]).unwrap(),
            Command::Run {
                apk: PathBuf::from("/tmp/a.apk")
            }
        );
        assert_eq!(
            parse(&["--headless", "/tmp/a.apk"]).unwrap(),
            Command::Run {
                apk: PathBuf::from("/tmp/a.apk")
            }
        );
    }

    #[test]
    fn errors_are_clear() {
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["run"]).is_err());
        assert!(parse(&["a.apk", "b.apk"]).is_err());
        assert!(parse(&["run", "a.apk", "extra"]).is_err());
    }
}
