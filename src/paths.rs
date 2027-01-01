//! Lokasi file & folder runtime TinyXDroid.
//!
//! Default: `%LOCALAPPDATA%\TinyXDroid` (Windows),
//! `~/Library/Application Support/TinyXDroid` (macOS), atau
//! `~/.local/share/tinyxdroid` (dev/Linux). Bisa dioverride dengan env
//! `TINYXDROID_HOME`.

use std::path::PathBuf;

pub const AVD_NAME: &str = "tinyxdroid";
pub const SYSTEM_IMAGE_API: &str = "37.2";
pub const SYSTEM_IMAGE_TAG: &str = "google_apis";
/// Apple Silicon memakai image arm64-v8a; Windows, Linux, dan Mac Intel
/// memakai image x86_64.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const SYSTEM_IMAGE_ABI: &str = "arm64-v8a";
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub const SYSTEM_IMAGE_ABI: &str = "x86_64";

/// Nilai `abi.type` / `hw.cpu.arch` di `config.ini` yang diterima launcher
/// Android Emulator. Berbeda dengan nama folder/ABI system image: untuk image
/// `arm64-v8a`, emulator mengharapkan `arm64` — `arm64-v8a` ditolak dengan
/// `FATAL | CPU Architecture 'arm64-v8a' is not supported by the QEMU2 emulator`.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const AVD_CPU_ARCH: &str = "arm64";
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
pub const AVD_CPU_ARCH: &str = "x86_64";

#[derive(Clone, Debug)]
pub struct Paths {
    pub root: PathBuf,
}

impl Paths {
    pub fn discover() -> Self {
        if let Some(dir) = std::env::var_os("TINYXDROID_HOME") {
            if !dir.is_empty() {
                return Self::with_root(PathBuf::from(dir));
            }
        }
        Self::with_root(default_root())
    }

    pub fn with_root(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn adb(&self) -> PathBuf {
        self.root.join("platform-tools").join(exe_name("adb"))
    }

    pub fn emulator(&self) -> PathBuf {
        self.root.join("emulator").join(exe_name("emulator"))
    }

    pub fn avd_home(&self) -> PathBuf {
        self.root.join("avd")
    }

    pub fn avd_dir(&self) -> PathBuf {
        self.avd_home().join(format!("{AVD_NAME}.avd"))
    }

    pub fn avd_ini(&self) -> PathBuf {
        self.avd_home().join(format!("{AVD_NAME}.ini"))
    }

    pub fn avd_config(&self) -> PathBuf {
        self.avd_dir().join("config.ini")
    }

    /// Path relatif (terhadap root) direktori system image, mis.
    /// `system-images/android-37.2/google_apis/x86_64` (tanpa slash akhir).
    pub fn system_image_rel(&self) -> String {
        format!("system-images/android-{SYSTEM_IMAGE_API}/{SYSTEM_IMAGE_TAG}/{SYSTEM_IMAGE_ABI}")
    }

    pub fn system_image_dir(&self) -> PathBuf {
        self.root.join(self.system_image_rel())
    }

    pub fn downloads(&self) -> PathBuf {
        self.root.join("downloads")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn log_file(&self) -> PathBuf {
        self.logs().join("tinyxdroid.log")
    }

    pub fn emulator_log(&self) -> PathBuf {
        self.logs().join("emulator.log")
    }

    pub fn marker_dir(&self) -> PathBuf {
        self.root.join(".components")
    }

    /// Data kecil milik TinyXDroid (mis. catatan APK yang sudah terpasang).
    pub fn state_dir(&self) -> PathBuf {
        self.root.join("state")
    }

    pub fn marker(&self, id: &str) -> PathBuf {
        self.marker_dir().join(format!("{id}.ok"))
    }

    /// Cek cepat apakah ketiga komponen utama runtime ada.
    pub fn runtime_installed(&self) -> bool {
        self.adb().is_file()
            && self.emulator().is_file()
            && self.system_image_dir().join("system.img").is_file()
    }
}

/// Nama executable sesuai target OS (dipilih saat kompilasi, jadi aman untuk
/// cross-compile Linux → Windows).
pub fn exe_name(name: &str) -> String {
    if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_string()
    }
}

fn default_root() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("TinyXDroid");
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return PathBuf::from(profile)
                .join("AppData")
                .join("Local")
                .join("TinyXDroid");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("TinyXDroid");
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join("tinyxdroid");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("tinyxdroid");
        }
    }
    std::env::temp_dir().join("tinyxdroid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_is_consistent() {
        let p = Paths::with_root("/tmp/txd");
        assert_eq!(p.adb(), PathBuf::from("/tmp/txd/platform-tools").join(exe_name("adb")));
        assert_eq!(p.emulator(), PathBuf::from("/tmp/txd/emulator").join(exe_name("emulator")));
        assert_eq!(p.avd_dir(), PathBuf::from("/tmp/txd/avd/tinyxdroid.avd"));
        assert_eq!(
            p.system_image_rel(),
            format!("system-images/android-37.2/google_apis/{SYSTEM_IMAGE_ABI}")
        );
        assert!(!p.runtime_installed());
    }
}
