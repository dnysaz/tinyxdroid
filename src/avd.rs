//! Pembuatan profil AVD `tinyxdroid` tanpa perlu `avdmanager` (Java).
//!
//! Emulator menemukan AVD lewat `ANDROID_AVD_HOME`:
//! - `avd/tinyxdroid.ini`   → menunjuk ke folder `.avd`
//! - `avd/tinyxdroid.avd/config.ini` → konfigurasi perangkat keras

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use crate::paths::{Paths, AVD_NAME, SYSTEM_IMAGE_API};

/// Isi `config.ini` AVD. Dipisah supaya gampang dites.
pub fn config_ini(paths: &Paths) -> String {
    // Sengaja netral: virtualisasi (WHPX/AEHD) ditangani emulator di host.
    let cores = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(2, 4);
    let sysdir = format!("{}/", paths.system_image_rel());

    format!(
        "AvdId={AVD_NAME}\n\
         PlayStore.enabled=false\n\
         abi.type={abi}\n\
         avd.ini.displayname=TinyXDroid\n\
         avd.ini.encoding=UTF-8\n\
         disk.dataPartition.size=6G\n\
         fastboot.chosenSnapshotFile=\n\
         fastboot.forceChosenSnapshotBoot=no\n\
         fastboot.forceColdBoot=no\n\
         fastboot.forceFastBoot=yes\n\
         hw.accelerometer=yes\n\
         hw.arc=false\n\
         hw.audioInput=yes\n\
         hw.battery=yes\n\
         hw.camera.back=virtualscene\n\
         hw.camera.front=emulated\n\
         hw.cpu.arch={abi}\n\
         hw.cpu.ncore={cores}\n\
         hw.dPad=no\n\
         hw.gps=yes\n\
         hw.gpu.enabled=yes\n\
         hw.gpu.mode=auto\n\
         hw.keyboard=yes\n\
         hw.lcd.density=420\n\
         hw.lcd.height=1920\n\
         hw.lcd.width=1080\n\
         hw.mainKeys=no\n\
         hw.ramSize=4096\n\
         hw.sdCard=yes\n\
         hw.sensors.orientation=yes\n\
         hw.sensors.proximity=yes\n\
         hw.trackBall=no\n\
         image.sysdir.1={sysdir}\n\
         runtime.network.latency=none\n\
         runtime.network.speed=full\n\
         showDeviceFrame=no\n\
         skin.dynamic=yes\n\
         skin.name=1080x1920\n\
         skin.path=_no_skin\n\
         tag.display=Google APIs\n\
         tag.id={tag}\n\
         vm.heapSize=256\n",
        abi = crate::paths::SYSTEM_IMAGE_ABI,
        tag = crate::paths::SYSTEM_IMAGE_TAG,
        sysdir = sysdir,
        cores = cores,
    )
}

/// Isi `tinyxdroid.ini` (menunjuk ke folder AVD).
pub fn avd_ini(paths: &Paths) -> String {
    format!(
        "avd.ini.encoding=UTF-8\npath={}\npath.rel=avd/{AVD_NAME}.avd\ntarget=android-{SYSTEM_IMAGE_API}\n",
        paths.avd_dir().display()
    )
}

fn write_if_changed(path: &Path, content: &str) -> Result<()> {
    if let Ok(existing) = fs::read_to_string(path) {
        if existing == content {
            return Ok(());
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, content)?;
    Ok(())
}

fn image_sysdir(config: &str) -> Option<&str> {
    config
        .lines()
        .find_map(|l| l.strip_prefix("image.sysdir.1="))
        .map(str::trim)
}

/// Pastikan file AVD ada. Bila system image berubah (mis. upgrade Android 11
/// → Android 17), data AVD lama (userdata, snapshot quickboot, cache) direset
/// agar tidak bootloop; data user di folder `.avd` dipertahankan bila image
/// masih sama.
pub fn ensure_avd(paths: &Paths) -> Result<()> {
    let desired_sysdir = format!("{}/", paths.system_image_rel());
    let config_path = paths.avd_config();
    if let Ok(existing) = fs::read_to_string(&config_path) {
        if image_sysdir(&existing).is_some_and(|old| old != desired_sysdir)
            && paths.avd_dir().exists()
        {
            fs::remove_dir_all(paths.avd_dir()).with_context(|| {
                format!(
                    "failed to reset old AVD data in {} (close the running emulator and try again)",
                    paths.avd_dir().display()
                )
            })?;
        }
    }
    fs::create_dir_all(paths.avd_home())?;
    fs::create_dir_all(paths.avd_dir())?;
    write_if_changed(&paths.avd_ini(), &avd_ini(paths))?;
    write_if_changed(&config_path, &config_ini(paths))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_contains_required_keys() {
        let p = Paths::with_root("/tmp/txd");
        let cfg = config_ini(&p);
        assert!(cfg.contains("AvdId=tinyxdroid\n"));
        assert!(cfg.contains("abi.type=x86_64\n"));
        assert!(cfg.contains("hw.cpu.arch=x86_64\n"));
        assert!(cfg.contains("image.sysdir.1=system-images/android-37.2/google_apis/x86_64/\n"));
        assert!(cfg.contains("tag.id=google_apis\n"));
        assert!(cfg.contains("hw.gpu.enabled=yes\n"));
        assert!(cfg.contains("fastboot.forceFastBoot=yes\n"));
        let cores_line = cfg.lines().find(|l| l.starts_with("hw.cpu.ncore=")).unwrap();
        let cores: u32 = cores_line.trim_start_matches("hw.cpu.ncore=").parse().unwrap();
        assert!((2..=4).contains(&cores));
    }

    #[test]
    fn ini_points_to_avd_dir() {
        let p = Paths::with_root("C:\\Users\\x\\AppData\\Local\\TinyXDroid");
        let ini = avd_ini(&p);
        assert!(ini.contains("path.rel=avd/tinyxdroid.avd\n"));
        assert!(ini.contains("target=android-37.2\n"));
        // Separator path mengikuti OS target (di Linux test memakai '/', di
        // Windows memakai '\'), jadi bandingkan lewat path yang sama.
        let expected = format!("path={}\n", p.avd_dir().display());
        assert!(ini.contains(&expected), "ini:\n{ini}\nexpected:\n{expected}");
    }

    #[test]
    fn ensure_avd_creates_files() {
        let dir = std::env::temp_dir().join(format!("tinyxdroid-avd-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = Paths::with_root(&dir);
        ensure_avd(&p).unwrap();
        assert!(p.avd_ini().is_file());
        assert!(p.avd_config().is_file());
        // data user (mis. userdata-qemu.img) tidak boleh hilang
        fs::write(p.avd_dir().join("userdata-qemu.img"), b"data").unwrap();
        ensure_avd(&p).unwrap();
        assert!(p.avd_dir().join("userdata-qemu.img").is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn ensure_avd_resets_data_when_image_changes() {
        let dir = std::env::temp_dir().join(format!("tinyxdroid-avd-migrate-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let p = Paths::with_root(&dir);
        fs::create_dir_all(p.avd_dir()).unwrap();
        fs::write(
            p.avd_config(),
            config_ini(&p).replace("android-37.2", "android-30"),
        )
        .unwrap();
        fs::write(p.avd_dir().join("userdata-qemu.img"), b"old").unwrap();
        fs::create_dir_all(p.avd_dir().join("snapshots/default_boot")).unwrap();
        fs::write(p.avd_dir().join("snapshots/default_boot/ram.bin"), b"snap").unwrap();

        ensure_avd(&p).unwrap();
        assert!(!p.avd_dir().join("userdata-qemu.img").exists());
        assert!(!p.avd_dir().join("snapshots").exists());
        let cfg = fs::read_to_string(p.avd_config()).unwrap();
        assert!(cfg.contains("image.sysdir.1=system-images/android-37.2/google_apis/x86_64/\n"));
        let ini = fs::read_to_string(p.avd_ini()).unwrap();
        assert!(ini.contains("target=android-37.2\n"));
        let _ = fs::remove_dir_all(&dir);
    }
}
