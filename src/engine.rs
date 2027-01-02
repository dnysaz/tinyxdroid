//! Orkestrasi mesin Android: start/stop emulator + install & launch APK.

use std::fs::{self, OpenOptions};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::adb::{combine, resolve_with_retry, Adb};
use crate::apk::{self, ApkInfo};
use crate::avd;
use crate::bootstrap;
use crate::paths::{Paths, AVD_NAME};
use crate::report::{EngineStatus, Reporter};
use crate::util::{file_name_lossy, first_line, hidden_command};

/// Timeout menunggu emulator terdaftar di `adb devices` (cold boot bisa
/// 1–4 menit di mesin lambat).
pub const EMULATOR_SPAWN_TIMEOUT: Duration = Duration::from_secs(240);
/// Timeout menunggu emulator online (`device`).
pub const DEVICE_ONLINE_TIMEOUT: Duration = Duration::from_secs(180);
/// Timeout menunggu `sys.boot_completed=1` (boot pertama bisa 1–3 menit).
pub const BOOT_TIMEOUT: Duration = Duration::from_secs(420);
/// Port console emulator pertama yang kita coba.
pub const EMULATOR_PORT: u16 = 5554;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOutcome {
    pub package: String,
    pub serial: String,
    pub component: Option<String>,
}

pub struct Engine<'a> {
    paths: &'a Paths,
}

impl<'a> Engine<'a> {
    pub fn new(paths: &'a Paths) -> Self {
        Self { paths }
    }

    /// Status emulator saat ini berdasarkan `adb devices`.
    pub fn current_status(&self) -> EngineStatus {
        if !self.paths.adb().is_file() {
            return EngineStatus::Stopped;
        }
        let Ok(devices) = Adb::new(self.paths).devices() else {
            return EngineStatus::Stopped;
        };
        match devices.into_iter().find(|d| d.serial.starts_with("emulator-")) {
            Some(d) if d.state == "device" => EngineStatus::Running { serial: d.serial },
            Some(d) => EngineStatus::Booting { serial: d.serial },
            None => EngineStatus::Stopped,
        }
    }

    /// Pastikan emulator berjalan dan Android selesai boot. Mengembalikan
    /// serial adb (mis. `emulator-5554`).
    pub fn ensure_running(&self, reporter: &Reporter) -> Result<String> {
        let started = Instant::now();
        let adb = Adb::new(self.paths);
        adb.start_server().context("failed to start adb server")?;

        let devices = adb.devices()?;
        let existing = devices
            .into_iter()
            .find(|d| d.serial.starts_with("emulator-"));

        let serial = match existing {
            Some(device) => {
                reporter.log(format!(
                    "Using a running emulator: {} ({})",
                    device.serial, device.state
                ));
                reporter.engine(if device.state == "device" {
                    EngineStatus::Running {
                        serial: device.serial.clone(),
                    }
                } else {
                    EngineStatus::Booting {
                        serial: device.serial.clone(),
                    }
                });
                device.serial
            }
            None => self.spawn_emulator(reporter)?,
        };

        reporter.engine(EngineStatus::Booting {
            serial: serial.clone(),
        });
        wait_for_device_online(self.paths, &serial, DEVICE_ONLINE_TIMEOUT, reporter)?;

        let device_adb = Adb::with_serial(self.paths, &serial);
        device_adb.wait_boot(BOOT_TIMEOUT, reporter)?;

        // Supaya aplikasi yang diluncurkan langsung terlihat.
        let _ = device_adb.run(&["shell", "wm", "dismiss-keyguard"]);

        reporter.engine(EngineStatus::Running {
            serial: serial.clone(),
        });
        reporter.log(format!(
            "Emulator ready in {:.1} seconds.",
            started.elapsed().as_secs_f32()
        ));
        Ok(serial)
    }

    fn spawn_emulator(&self, reporter: &Reporter) -> Result<String> {
        if !self.paths.emulator().is_file() {
            bail!(
                "emulator not found at {} (runtime is not installed)",
                self.paths.emulator().display()
            );
        }
        avd::ensure_avd(self.paths)?;
        fs::create_dir_all(self.paths.logs())?;

        let settings = crate::settings::load(self.paths);
        let profile = avd::effective_profile(&settings);
        let host_desc = profile
            .host_ram_mb
            .map(|mb| format!("{:.1} GB", mb as f32 / 1024.0))
            .unwrap_or_else(|| "unknown".to_string());
        let devices = format!(
            "audio {}, mic {}, cameras {}; orientation {}; quickboot {}",
            if settings.audio_output { "on" } else { "off" },
            if settings.audio_input { "on" } else { "off" },
            if settings.camera_back || settings.camera_front { "on" } else { "off" },
            if settings.orientation == crate::settings::Orientation::Landscape { "landscape" } else { "portrait" },
            if settings.quickboot { "on" } else { "off" },
        );
        if profile.low_memory {
            reporter.log(format!(
                "Low-memory mode: host RAM is {host_desc}. Using {} MB guest RAM, {} CPU cores, {}x{} @ {} dpi; {devices}.",
                profile.guest_ram_mb,
                profile.cores,
                profile.lcd_width,
                profile.lcd_height,
                profile.lcd_density
            ));
        } else {
            reporter.log(format!(
                "Lightweight profile: host RAM is {host_desc}; using {} MB guest RAM, {} CPU cores, {}x{} @ {} dpi; {devices}.",
                profile.guest_ram_mb,
                profile.cores,
                profile.lcd_width,
                profile.lcd_height,
                profile.lcd_density
            ));
        }

        // GPU: di Windows `auto` dapat memilih render software (lavapipe) walau
        // GPU host ada; `host` memakai GPU asli dan jauh lebih cepat.
        let gpu_mode = settings.gpu_arg();
        if cfg!(windows) {
            reporter.log(format!(
                "Graphics: host GPU forced (-gpu {gpu_mode}) so rendering does not fall back to software."
            ));
        } else {
            reporter.log(format!("Graphics: -gpu {gpu_mode}."));
        }

        // Diagnostik akselerasi hardware: penyebab paling umum boot sangat lambat.
        match check_accel(&self.paths.emulator()) {
            Some(info) if info.ok => {
                reporter.log(format!("Hardware acceleration: {}", info.message));
            }
            Some(info) => {
                reporter.log(format!(
                    "WARNING: hardware acceleration is not active — {}. Android boot may be very slow (5–15 minutes).",
                    info.message
                ));
                reporter.log(accel_hint());
            }
            None => reporter.log(
                "Could not check hardware acceleration (emulator -accel-check returned no result).",
            ),
        }

        // Info quickboot: cold boot pertama memang lama, boot berikutnya cepat
        // bila snapshot tersimpan (emulator dihentikan dengan rapi).
        let snapshot = self
            .paths
            .avd_dir()
            .join("snapshots")
            .join("default_boot");
        if snapshot.join("ram.bin").is_file() {
            reporter.log("Quickboot: snapshot found — boot should be fast.");
        } else {
            reporter.log(
                "Quickboot: no snapshot yet — the first boot (cold boot) can take 1–4 minutes. Later boots are faster if the emulator is stopped with the Stop button.",
            );
        }

        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.paths.emulator_log())
            .context("failed to open emulator log")?;
        let log_err = log.try_clone()?;

        let mut cmd = std::process::Command::new(self.paths.emulator());
        cmd.arg("-avd")
            .arg(AVD_NAME)
            .arg("-port")
            .arg(EMULATOR_PORT.to_string())
            .arg("-gpu")
            .arg(gpu_mode)
            .arg("-memory")
            .arg(profile.guest_ram_mb.to_string())
            .arg("-cores")
            .arg(profile.cores.to_string())
            .arg("-no-boot-anim")
            .arg("-no-metrics")
            .arg("-netdelay")
            .arg("none")
            .arg("-netspeed")
            .arg("full");
        if !settings.audio_output {
            cmd.arg("-no-audio");
        }
        cmd.current_dir(&self.paths.root)
            .env("ANDROID_SDK_ROOT", &self.paths.root)
            .env("ANDROID_HOME", &self.paths.root)
            .env("ANDROID_AVD_HOME", self.paths.avd_home())
            .env("ANDROID_EMULATOR_HOME", &self.paths.root)
            .env("ANDROID_USER_HOME", &self.paths.root)
            .stdin(Stdio::null())
            .stdout(Stdio::from(log))
            .stderr(Stdio::from(log_err));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP.
            //
            // Jangan pakai DETACHED_PROCESS: emulator.exe, qemu-system-x86_64.exe,
            // dan netsimd.exe semuanya program console (CUI). Tanpa console,
            // Windows membuatkan console BARU yang terlihat untuk anak CUI
            // pertama — itulah jendela cmd berisi dump konfigurasi netsimd
            // ("no_shutdown: false, idle_shutdown_timeout: None, ...").
            //
            // CREATE_NO_WINDOW memberi emulator sebuah console tersembunyi;
            // qemu dan netsimd (di-spawn dengan flags 0) mewarisi console
            // tersembunyi itu, jadi tidak ada jendela cmd tambahan. Jendela GUI
            // emulator tetap tampil normal. CREATE_NEW_PROCESS_GROUP membuat
            // emulator tetap hidup mandiri walau launcher ditutup.
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
        }

        reporter.log("Starting the Android emulator (first start can take 1–3 minutes)...");
        let mut child = cmd.spawn().context("failed to start the emulator")?;
        reporter.log(format!(
            "Emulator started (PID {}). Log: {}",
            child.id(),
            self.paths.emulator_log().display()
        ));

        let expected_serial = format!("emulator-{EMULATOR_PORT}");
        let start = Instant::now();
        let mut last_progress = Instant::now() - Duration::from_secs(60);
        loop {
            // Gagal cepat bila emulator langsung keluar (mis. konfigurasi AVD
            // ditolak) daripada menunggu timeout tanpa guna.
            if let Ok(Some(status)) = child.try_wait() {
                bail!(
                    "emulator exited early ({status}) before appearing in adb. Check the log: {}",
                    self.paths.emulator_log().display()
                );
            }
            if let Ok(devices) = Adb::new(self.paths).devices() {
                if let Some(d) = devices.iter().find(|d| d.serial == expected_serial) {
                    reporter.log(format!("Emulator detected in adb: {} ({})", d.serial, d.state));
                    return Ok(d.serial.clone());
                }
            }
            if start.elapsed() >= EMULATOR_SPAWN_TIMEOUT {
                bail!(
                    "emulator did not appear in adb after {} seconds. Check the log: {}",
                    EMULATOR_SPAWN_TIMEOUT.as_secs(),
                    self.paths.emulator_log().display()
                );
            }
            if last_progress.elapsed() >= Duration::from_secs(2) {
                last_progress = Instant::now();
                reporter.progress(
                    format!(
                        "Starting emulator... ({}s)",
                        start.elapsed().as_secs()
                    ),
                    0,
                    0,
                );
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    /// Hentikan emulator dengan rapi supaya snapshot quickboot tersimpan.
    pub fn stop(&self, reporter: &Reporter) -> Result<()> {
        let adb = Adb::new(self.paths);
        if !self.paths.adb().is_file() {
            reporter.log("Runtime is not installed; there is no emulator to stop.");
            reporter.engine(EngineStatus::Stopped);
            return Ok(());
        }
        let devices = adb.devices()?;
        let Some(device) = devices
            .into_iter()
            .find(|d| d.serial.starts_with("emulator-"))
        else {
            reporter.log("The emulator is not running.");
            reporter.engine(EngineStatus::Stopped);
            return Ok(());
        };

        let device_adb = Adb::with_serial(self.paths, &device.serial);
        device_adb.emu_kill().context("failed to send the emu kill command")?;
        reporter.log(format!(
            "Stopping {} (quickboot snapshot is saved when possible)...",
            device.serial
        ));

        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(30) {
            let still_there = adb
                .devices()
                .map(|devs| devs.iter().any(|d| d.serial == device.serial))
                .unwrap_or(false);
            if !still_there {
                reporter.engine(EngineStatus::Stopped);
                reporter.log("Emulator stopped.");
                return Ok(());
            }
            reporter.progress(
                format!("Waiting for emulator to stop... ({}s)", start.elapsed().as_secs()),
                0,
                0,
            );
            std::thread::sleep(Duration::from_millis(500));
        }
        reporter.engine(EngineStatus::Stopped);
        reporter.log(&format!(
            "The emulator has not stopped after 30 seconds; check {} if needed.",
            task_manager_name()
        ));
        Ok(())
    }

    /// Alur lengkap: pastikan runtime & emulator siap → install APK → launch.
    pub fn launch_apk(&self, apk_path: &Path, reporter: &Reporter) -> Result<LaunchOutcome> {
        let started = Instant::now();
        if !apk_path.is_file() {
            bail!("APK file not found: {}", apk_path.display());
        }

        // 1. Runtime (unduh bila perlu).
        bootstrap::ensure_runtime(self.paths, reporter)?;
        avd::ensure_avd(self.paths)?;

        // 2. Baca manifest APK lebih awal supaya package & activity diketahui.
        let parsed: Option<ApkInfo> = match apk::parse_apk(apk_path) {
            Ok(info) => {
                reporter.log(format!(
                    "APK: {} — launcher activity: {}",
                    info.package,
                    info.launch_activity.as_deref().unwrap_or("(unknown)")
                ));
                Some(info)
            }
            Err(e) => {
                reporter.log(format!(
                    "Warning: could not read the APK manifest ({e:#}); the package will be detected after install."
                ));
                None
            }
        };

        // 3. Emulator siap.
        let serial = self.ensure_running(reporter)?;
        let adb = Adb::with_serial(self.paths, &serial);

        // 4-5. Install + tentukan package. Bila APK sama persis dengan yang
        // terakhir dipasang dan package-nya masih ada di emulator, lewati
        // `adb install` (bisa puluhan detik untuk game/APK besar).
        let skip_install = parsed
            .as_ref()
            .map(|info| same_apk_installed(self.paths, &adb, &info.package, apk_path))
            .unwrap_or(false);

        let package: String;
        if skip_install {
            package = parsed
                .as_ref()
                .map(|info| info.package.clone())
                .unwrap_or_default();
            reporter.log(format!(
                "{package} is already installed from the same APK; reinstall skipped."
            ));
        } else {
            reporter.log(format!("Installing {} ...", file_name_lossy(apk_path)));
            reporter.progress("Installing APK...", 0, 0);
            let packages_before = if parsed.is_none() {
                adb.packages(true).ok()
            } else {
                None
            };
            let install_started = Instant::now();
            let install_output = adb.install(apk_path)?;
            reporter.log(format!(
                "adb install: {} ({:.1}s)",
                first_line(&install_output),
                install_started.elapsed().as_secs_f32()
            ));
            package = match &parsed {
                Some(info) => info.package.clone(),
                None => {
                    let after = adb.packages(true)?;
                    let before = packages_before.unwrap_or_default();
                    after
                        .difference(&before)
                        .next()
                        .cloned()
                        .ok_or_else(|| {
                            anyhow::anyhow!(
                                "The APK is installed but its package could not be determined from the manifest. Remove the old app or use another APK."
                            )
                        })?
                }
            };
            record_installed(self.paths, &package, apk_path);
        }

        // 6. Tentukan komponen activity peluncur.
        let component = match parsed.as_ref().and_then(|i| i.component()) {
            Some(component) => Some(component),
            None => {
                reporter.log("Resolving launcher activity via PackageManager...");
                resolve_with_retry(&adb, &package, 6)
            }
        };

        // 7. Bangunkan layar & buka keyguard.
        let _ = adb.run(&["shell", "input", "keyevent", "KEYCODE_WAKEUP"]);
        let _ = adb.run(&["shell", "wm", "dismiss-keyguard"]);

        // 8. Launch: am start → fallback monkey.
        reporter.log(format!("Launching {} ...", package));
        reporter.progress("Launching app...", 0, 0);
        let mut launched_component = None;
        match &component {
            Some(comp) => match adb.am_start(comp) {
                Ok(_) => launched_component = Some(comp.clone()),
                Err(e) => {
                    reporter.log(format!(
                        "am start with an explicit component failed ({e:#}); trying monkey..."
                    ));
                }
            },
            None => {}
        }
        if launched_component.is_none() {
            adb.monkey_launch(&package).with_context(|| {
                format!("failed to launch {package} (no matching launcher activity)")
            })?;
        }

        // 9. Fokuskan jendela emulator (Fase 1 masih memakai window emulator).
        #[cfg(windows)]
        {
            let _ = crate::focus::focus_emulator(AVD_NAME);
        }

        reporter.clear_progress();
        reporter.log(format!(
            "{} is running on {} (total {:.1} seconds).",
            package,
            serial,
            started.elapsed().as_secs_f32()
        ));

        Ok(LaunchOutcome {
            package,
            serial,
            component: launched_component,
        })
    }
}

fn wait_for_device_online(
    paths: &Paths,
    serial: &str,
    timeout: Duration,
    reporter: &Reporter,
) -> Result<()> {
    let start = Instant::now();
    let mut last_progress = Instant::now() - Duration::from_secs(60);
    loop {
        if let Ok(devices) = Adb::new(paths).devices() {
            if let Some(d) = devices.iter().find(|d| d.serial == serial) {
                if d.state == "device" {
                    return Ok(());
                }
            }
        }
        if start.elapsed() >= timeout {
            bail!(
                "timed out waiting for {serial} to come online in adb ({} seconds)",
                timeout.as_secs()
            );
        }
        if last_progress.elapsed() >= Duration::from_secs(2) {
            last_progress = Instant::now();
            reporter.progress(
                format!(
                    "Connecting to emulator... ({}s)",
                    start.elapsed().as_secs()
                ),
                0,
                0,
            );
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Dipakai GUI untuk membuka APK dari path mana pun.
pub fn validate_apk_path(apk: &Path) -> Result<()> {
    if !apk.is_file() {
        bail!("file not found: {}", apk.display());
    }
    let is_apk = apk
        .extension()
        .map(|e| e.to_string_lossy().eq_ignore_ascii_case("apk"))
        .unwrap_or(false);
    if !is_apk {
        bail!("not an .apk file: {}", apk.display());
    }
    Ok(())
}

/// Hasil `emulator -accel-check`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccelInfo {
    pub ok: bool,
    pub message: String,
}

fn accel_hint() -> &'static str {
    #[cfg(windows)]
    {
        "Enable the Windows feature 'Windows Hypervisor Platform' (Windows Features → restart) or install the AEHD driver, then try again."
    }
    #[cfg(target_os = "macos")]
    {
        "Make sure Hypervisor.framework is available: use a Mac with Intel VT-x or Apple Silicon, close other virtual machines, then try again."
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        "Enable hardware virtualization in the BIOS/firmware, then try again."
    }
}

fn task_manager_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Activity Monitor"
    } else {
        "Task Manager"
    }
}

/// Parse output `emulator -accel-check`, mis.:
/// ```text
/// accel:
/// 0
/// WHPX(10.0.19045) is installed and usable.
/// accel
/// ```
pub fn parse_accel_check(output: &str) -> Option<AccelInfo> {
    let lines: Vec<&str> = output
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let start = lines.iter().position(|l| *l == "accel:")?;
    let status: i32 = lines.get(start + 1)?.parse().ok()?;
    let mut message_parts = Vec::new();
    for line in lines.iter().skip(start + 2) {
        if *line == "accel" {
            break;
        }
        message_parts.push(*line);
    }
    let message = if message_parts.is_empty() {
        format!("status {status}")
    } else {
        message_parts.join(" ")
    };
    Some(AccelInfo {
        ok: status == 0,
        message,
    })
}

fn check_accel(emulator: &Path) -> Option<AccelInfo> {
    let out = hidden_command(emulator)
        .arg("-accel-check")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let combined = combine(
        &String::from_utf8_lossy(&out.stdout),
        &String::from_utf8_lossy(&out.stderr),
    );
    parse_accel_check(&combined)
}

/// File penanda "APK ini sudah terpasang" per package (di `state/`).
fn stamp_file(paths: &Paths, package: &str) -> std::path::PathBuf {
    let safe: String = package
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let safe = if safe.is_empty() { "package".to_string() } else { safe };
    paths.state_dir().join(format!("{safe}.stamp"))
}

/// Sidik jari APK: path kanonik + ukuran + waktu modifikasi.
fn apk_fingerprint(apk: &Path) -> String {
    use std::time::UNIX_EPOCH;
    let meta = fs::metadata(apk).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let canonical = fs::canonicalize(apk).unwrap_or_else(|_| apk.to_path_buf());
    format!("{}|{}|{}", canonical.display(), size, mtime)
}

fn record_installed(paths: &Paths, package: &str, apk: &Path) {
    let path = stamp_file(paths, package);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(path, apk_fingerprint(apk));
}

/// True bila APK ini sama dengan yang terakhir berhasil dipasang untuk
/// package tersebut DAN package-nya masih terpasang di emulator.
fn same_apk_installed(paths: &Paths, adb: &Adb<'_>, package: &str, apk: &Path) -> bool {
    let Ok(previous) = fs::read_to_string(stamp_file(paths, package)) else {
        return false;
    };
    if previous.trim() != apk_fingerprint(apk) {
        return false;
    }
    match adb.shell(&format!("pm path {package}")) {
        Ok(out) => out.lines().any(|l| l.trim().starts_with("package:")),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_accel_check_ok_and_fail() {
        let ok = "accel:\n0\nWHPX(10.0.19045) is installed and usable.\naccel\n";
        let info = parse_accel_check(ok).unwrap();
        assert!(info.ok);
        assert!(info.message.contains("WHPX"));

        let bad = "accel:\n1\nAndroid Emulator Hypervisor Driver is not installed.\naccel\n";
        let info = parse_accel_check(bad).unwrap();
        assert!(!info.ok);
        assert!(info.message.contains("not installed"));

        assert!(parse_accel_check("sampah").is_none());
    }

    #[test]
    fn stamp_roundtrip_and_detects_changed_apk() {
        let dir = std::env::temp_dir().join(format!("tinyxdroid-stamp-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let paths = Paths::with_root(&dir);
        let apk = dir.join("app.apk");
        fs::write(&apk, b"versi-1").unwrap();

        assert!(!fs::read_to_string(stamp_file(&paths, "com.example.app"))
            .map(|s| s == apk_fingerprint(&apk))
            .unwrap_or(false));
        record_installed(&paths, "com.example.app", &apk);
        let saved = fs::read_to_string(stamp_file(&paths, "com.example.app")).unwrap();
        assert_eq!(saved, apk_fingerprint(&apk));

        // APK berubah ukuran → sidik jari berubah.
        fs::write(&apk, b"versi-2-lebih-panjang").unwrap();
        assert_ne!(saved, apk_fingerprint(&apk));

        // Nama package aneh tidak boleh keluar dari folder state/.
        let weird = stamp_file(&paths, "../../evil/pkg");
        assert_eq!(weird.parent().unwrap(), paths.state_dir().as_path());

        let _ = fs::remove_dir_all(&dir);
    }
}
