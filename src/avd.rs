//! Pembuatan profil AVD `tinyxdroid` tanpa perlu `avdmanager` (Java).
//!
//! Emulator menemukan AVD lewat `ANDROID_AVD_HOME`:
//! - `avd/tinyxdroid.ini`   → menunjuk ke folder `.avd`
//! - `avd/tinyxdroid.avd/config.ini` → konfigurasi perangkat keras
//!
//! Profil perangkat keras dioptimalkan untuk boot & render yang cepat: layar
//! 720x1280 @ 320 dpi, kamera dan audio mati, dan RAM guest menyesuaikan RAM
//! host (2 GB pada laptop 8 GB, 3 GB pada host lebih besar).

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

use crate::paths::{Paths, AVD_NAME, SYSTEM_IMAGE_API};

const GIB: u64 = 1024 * 1024 * 1024;

/// Profil perangkat keras AVD yang dipilih dari RAM host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvdProfile {
    pub host_ram_mb: Option<u32>,
    pub guest_ram_mb: u32,
    pub cores: u32,
    pub lcd_width: u32,
    pub lcd_height: u32,
    pub lcd_density: u32,
    pub low_memory: bool,
}

/// Total RAM host dalam byte, atau `None` bila tidak bisa dideteksi.
pub fn host_ram_bytes() -> Option<u64> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::SystemInformation::{
            GlobalMemoryStatusEx, MEMORYSTATUSEX,
        };
        unsafe {
            let mut status: MEMORYSTATUSEX = std::mem::zeroed();
            status.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut status) != 0 {
                Some(status.ullTotalPhys)
            } else {
                None
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8_lossy(&out.stdout).trim().parse().ok()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let text = fs::read_to_string("/proc/meminfo").ok()?;
        let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
        let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kb * 1024)
    }
}

/// Hitung profil AVD ringan dari total RAM host dan jumlah CPU.
///
/// Layar 720x1280 @ 320 dpi dipakai untuk semua host: ~2x lebih sedikit piksel
/// yang dirender daripada 1080x1920 @ 420 dpi, jadi boot dan UI jauh lebih
/// responsif. Kamera (virtualscene/emulated) dan audio selalu mati karena
/// virtualscene camera memakan CPU/GPU cukup besar.
///
/// - Host ≤ 9 GiB (laptop 8 GB) atau RAM tidak terdeteksi: 2048 MB, 2 core.
/// - Host lebih besar: 3072 MB, hingga 4 core.
pub fn profile_for(host_ram_bytes: Option<u64>, cpus: usize) -> AvdProfile {
    let host_ram_mb = host_ram_bytes.map(|b| (b / (1024 * 1024)) as u32);
    let low_memory = host_ram_bytes.map_or(true, |b| b <= 9 * GIB);
    let guest_ram_mb = if low_memory { 2048 } else { 3072 };
    let cores = if low_memory {
        2
    } else {
        cpus.clamp(2, 4) as u32
    };
    AvdProfile {
        host_ram_mb,
        guest_ram_mb,
        cores,
        lcd_width: 720,
        lcd_height: 1280,
        lcd_density: 320,
        low_memory,
    }
}

/// Profil yang aktif untuk mesin ini.
pub fn active_profile() -> AvdProfile {
    let cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    profile_for(host_ram_bytes(), cpus)
}

/// Mode GPU default untuk emulator.
///
/// Di Windows, `auto` bisa memilih renderer software (lavapipe/SwiftShader)
/// walau GPU host (mis. NVIDIA RTX) tersedia, sehingga boot dan UI sangat
/// lambat. Paksa `host` agar GPU asli dipakai. Platform lain tetap `auto`.
pub fn gpu_mode() -> &'static str {
    if let Ok(value) = std::env::var("TINYXDROID_GPU") {
        match value.trim().to_ascii_lowercase().as_str() {
            "host" => return "host",
            "auto" => return "auto",
            "software" => return "software",
            "swiftshader" => return "swiftshader",
            "swangle" => return "swangle",
            _ => {}
        }
    }
    if cfg!(windows) {
        "host"
    } else {
        "auto"
    }
}

/// Isi `config.ini` AVD. Dipisah supaya gampang dites.
pub fn config_ini(paths: &Paths) -> String {
    let profile = active_profile();
    let sysdir = format!("{}/", paths.system_image_rel());

    format!(
        "AvdId={AVD_NAME}\n\
         PlayStore.enabled=false\n\
         abi.type={cpu_arch}\n\
         avd.ini.displayname=TinyXDroid\n\
         avd.ini.encoding=UTF-8\n\
         disk.dataPartition.size=6G\n\
         fastboot.chosenSnapshotFile=\n\
         fastboot.forceChosenSnapshotBoot=no\n\
         fastboot.forceColdBoot=no\n\
         fastboot.forceFastBoot=yes\n\
         hw.accelerometer=yes\n\
         hw.arc=false\n\
         hw.audioInput=no\n\
         hw.battery=yes\n\
         hw.camera.back=none\n\
         hw.camera.front=none\n\
         hw.cpu.arch={cpu_arch}\n\
         hw.cpu.ncore={cores}\n\
         hw.dPad=no\n\
         hw.gps=yes\n\
         hw.gpu.enabled=yes\n\
         hw.gpu.mode={gpu_mode}\n\
         hw.keyboard=yes\n\
         hw.lcd.density={density}\n\
         hw.lcd.height={height}\n\
         hw.lcd.width={width}\n\
         hw.mainKeys=no\n\
         hw.ramSize={ram}\n\
         hw.sdCard=yes\n\
         hw.sensors.orientation=yes\n\
         hw.sensors.proximity=yes\n\
         hw.trackBall=no\n\
         image.sysdir.1={sysdir}\n\
         runtime.network.latency=none\n\
         runtime.network.speed=full\n\
         showDeviceFrame=no\n\
         skin.dynamic=yes\n\
         skin.name={width}x{height}\n\
         skin.path=_no_skin\n\
         tag.display=Google APIs\n\
         tag.id={tag}\n\
         vm.heapSize=256\n",
        cpu_arch = crate::paths::AVD_CPU_ARCH,
        tag = crate::paths::SYSTEM_IMAGE_TAG,
        sysdir = sysdir,
        gpu_mode = gpu_mode(),
        cores = profile.cores,
        density = profile.lcd_density,
        width = profile.lcd_width,
        height = profile.lcd_height,
        ram = profile.guest_ram_mb,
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
    fn low_memory_profile_fits_8gb_host() {
        let p = profile_for(Some(8 * GIB), 8);
        assert!(p.low_memory);
        assert_eq!(p.guest_ram_mb, 2048);
        assert_eq!(p.cores, 2);
        assert_eq!((p.lcd_width, p.lcd_height, p.lcd_density), (720, 1280, 320));
    }

    #[test]
    fn lightweight_profile_used_on_large_hosts() {
        let p = profile_for(Some(16 * GIB), 8);
        assert!(!p.low_memory);
        assert_eq!(p.guest_ram_mb, 3072);
        assert_eq!(p.cores, 4);
        assert_eq!((p.lcd_width, p.lcd_height, p.lcd_density), (720, 1280, 320));

        let mid = profile_for(Some(12 * GIB), 4);
        assert!(!mid.low_memory);
        assert_eq!(mid.guest_ram_mb, 3072);
        assert_eq!((mid.lcd_width, mid.lcd_height, mid.lcd_density), (720, 1280, 320));
    }

    #[test]
    fn config_uses_host_gpu_on_windows() {
        let p = Paths::with_root("/tmp/txd");
        let cfg = config_ini(&p);
        if cfg!(windows) {
            assert!(cfg.contains("hw.gpu.enabled=yes\n"));
            assert!(cfg.contains("hw.gpu.mode=host\n"));
        } else {
            assert!(cfg.contains("hw.gpu.mode=auto\n"));
        }
    }

    #[test]
    fn config_disables_heavy_devices() {
        let p = Paths::with_root("/tmp/txd");
        let cfg = config_ini(&p);
        assert!(cfg.contains("hw.camera.back=none\n"));
        assert!(cfg.contains("hw.camera.front=none\n"));
        assert!(cfg.contains("hw.audioInput=no\n"));
    }

    #[test]
    fn unknown_host_memory_defaults_to_low_memory() {
        let p = profile_for(None, 4);
        assert!(p.low_memory);
        assert_eq!(p.guest_ram_mb, 2048);
    }

    #[test]
    fn config_contains_required_keys() {
        let p = Paths::with_root("/tmp/txd");
        let cfg = config_ini(&p);
        assert!(cfg.contains("AvdId=tinyxdroid\n"));
        assert!(cfg.contains(&format!("abi.type={}\n", crate::paths::AVD_CPU_ARCH)));
        assert!(cfg.contains(&format!("hw.cpu.arch={}\n", crate::paths::AVD_CPU_ARCH)));
        assert!(cfg.contains(&format!(
            "image.sysdir.1=system-images/android-37.2/google_apis/{}/\n",
            crate::paths::SYSTEM_IMAGE_ABI
        )));
        assert!(cfg.contains("tag.id=google_apis\n"));
        assert!(cfg.contains("hw.gpu.enabled=yes\n"));
        assert!(cfg.contains("fastboot.forceFastBoot=yes\n"));
        let cores_line = cfg.lines().find(|l| l.starts_with("hw.cpu.ncore=")).unwrap();
        let cores: u32 = cores_line.trim_start_matches("hw.cpu.ncore=").parse().unwrap();
        assert!((2..=4).contains(&cores));
        let ram_line = cfg.lines().find(|l| l.starts_with("hw.ramSize=")).unwrap();
        let ram: u32 = ram_line.trim_start_matches("hw.ramSize=").parse().unwrap();
        assert!((1536..=4096).contains(&ram));
    }

    #[test]
    fn cpu_arch_is_qemu2_compatible_while_sysdir_uses_abi() {
        let p = Paths::with_root("/tmp/txd");
        let cfg = config_ini(&p);
        assert!(matches!(crate::paths::AVD_CPU_ARCH, "arm64" | "x86_64"));
        assert!(!cfg.contains("abi.type=arm64-v8a\n"));
        assert!(!cfg.contains("hw.cpu.arch=arm64-v8a\n"));

        #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
        {
            assert_eq!(crate::paths::SYSTEM_IMAGE_ABI, "arm64-v8a");
            assert_eq!(crate::paths::AVD_CPU_ARCH, "arm64");
            assert!(cfg.contains("abi.type=arm64\n"));
            assert!(cfg.contains("hw.cpu.arch=arm64\n"));
            assert!(cfg.contains("image.sysdir.1=system-images/android-37.2/google_apis/arm64-v8a/\n"));
        }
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
        assert!(cfg.contains(&format!(
            "image.sysdir.1=system-images/android-37.2/google_apis/{}/\n",
            crate::paths::SYSTEM_IMAGE_ABI
        )));
        let ini = fs::read_to_string(p.avd_ini()).unwrap();
        assert!(ini.contains("target=android-37.2\n"));
        let _ = fs::remove_dir_all(&dir);
    }
}
