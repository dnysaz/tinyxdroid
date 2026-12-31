//! Aksi tingkat tinggi yang dipakai bersama oleh GUI dan CLI.

use std::path::Path;

use anyhow::Result;

use crate::avd;
use crate::bootstrap;
use crate::engine::Engine;
use crate::paths::Paths;
use crate::report::{EngineStatus, Reporter};

/// Unduh/pasang runtime bila perlu, lalu siapkan profil AVD.
pub fn ensure_runtime_and_avd(paths: &Paths, reporter: &Reporter) -> Result<()> {
    bootstrap::ensure_runtime(paths, reporter)?;
    avd::ensure_avd(paths)?;
    Ok(())
}

/// `setup`: runtime + AVD + registrasi asosiasi `.apk`.
pub fn setup_all(paths: &Paths, reporter: &Reporter) -> Result<String> {
    ensure_runtime_and_avd(paths, reporter)?;
    reporter.log("AVD profile 'tinyxdroid' is ready.");
    register_association(paths, reporter);
    Ok("Runtime is ready.".to_string())
}

/// Daftarkan TinyXDroid sebagai pembuka `.apk`.
pub fn register_association(paths: &Paths, reporter: &Reporter) {
    #[cfg(windows)]
    {
        let _ = paths;
        match crate::fileassoc::register() {
            Ok(exe) => reporter.log(format!(
                "Registered .apk association (HKCU) for {}. Right-click an APK → Open with → TinyXDroid, then check 'Always'.",
                exe.display()
            )),
            Err(e) => reporter.log(format!(
                "Warning: failed to register the .apk association: {e:#}"
            )),
        }
    }
    #[cfg(target_os = "macos")]
    {
        let _ = paths;
        match crate::fileassoc::register() {
            Ok(exe) => reporter.log(format!(
                "Registered TinyXDroid for .apk files on macOS ({}). Double-click an APK to open it, or choose TinyXDroid in Finder → Open With.",
                exe.display()
            )),
            Err(e) => reporter.log(format!(
                "Warning: failed to register the .apk association: {e:#}"
            )),
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = paths;
        reporter.log(".apk file association is only available when TinyXDroid runs on Windows or macOS.");
    }
}

/// Buka APK: pastikan runtime, install, lalu jalankan aplikasinya.
pub fn open_apk(paths: &Paths, apk: &Path, reporter: &Reporter) -> Result<String> {
    crate::engine::validate_apk_path(apk)?;
    let outcome = Engine::new(paths).launch_apk(apk, reporter)?;
    Ok(format!("{} is running ({}).", outcome.package, outcome.serial))
}

/// Nyalakan emulator (tanpa install APK).
pub fn start_engine(paths: &Paths, reporter: &Reporter) -> Result<String> {
    let serial = Engine::new(paths).ensure_running(reporter)?;
    Ok(format!("Android is running on {serial}."))
}

/// Matikan emulator dengan rapi.
pub fn stop_engine(paths: &Paths, reporter: &Reporter) -> Result<String> {
    Engine::new(paths).stop(reporter)?;
    reporter.engine(EngineStatus::Stopped);
    Ok("Emulator stopped.".to_string())
}

/// Ringkasan status untuk `tinyxdroid.exe status`.
pub fn status_summary(paths: &Paths) -> String {
    let runtime = if paths.runtime_installed() {
        "installed"
    } else {
        "NOT installed (run: tinyxdroid setup)"
    };
    let engine = Engine::new(paths).current_status();
    format!(
        "TinyXDroid {}\nroot runtime : {}\nruntime      : {}\nemulator     : {}\n",
        env!("CARGO_PKG_VERSION"),
        paths.root.display(),
        runtime,
        engine
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_apk_rejects_non_apk() {
        let dir = std::env::temp_dir().join(format!("tinyxdroid-actions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("file.txt");
        std::fs::write(&txt, b"x").unwrap();
        let paths = Paths::with_root(&dir);
        let err = open_apk(&paths, &txt, &Reporter::noop()).unwrap_err();
        assert!(err.to_string().contains("not an .apk file"));
        let missing = dir.join("missing.apk");
        let err = open_apk(&paths, &missing, &Reporter::noop()).unwrap_err();
        assert!(err.to_string().contains("not found"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_summary_mentions_runtime() {
        let paths = Paths::with_root("/tmp/txd-not-installed");
        let s = status_summary(&paths);
        assert!(s.contains("NOT installed"));
        assert!(s.contains("emulator"));
    }
}
