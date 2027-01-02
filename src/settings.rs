//! Pengaturan aplikasi yang disimpan di `state/settings.json`.
//!
//! Semua opsi di menu Settings disimpan di sini. Pengaturan emulator (resolusi,
//! orientasi, audio, kamera, GPU, RAM/CPU, quickboot) dibaca oleh `avd.rs` dan
//! `engine.rs` saat menyiapkan/menjalankan emulator.

use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::paths::Paths;

/// Pilihan resolusi layar (lebar, tinggi, dpi) dalam orientasi portrait.
pub const RESOLUTIONS: &[(u32, u32, u32, &str)] = &[
    (480, 854, 240, "480 × 854 (small, fastest)"),
    (720, 1280, 320, "720 × 1280 (default, fast)"),
    (1080, 1920, 420, "1080 × 1920 (Full HD)"),
    (1080, 2400, 440, "1080 × 2400 (tall)"),
    (1440, 2560, 560, "1440 × 2560 (2K, heavy)"),
];

/// Pilihan RAM guest (MB); 0 = otomatis dari profil host.
pub const RAM_CHOICES: &[(u32, &str)] = &[
    (0, "Auto (from host RAM)"),
    (2048, "2048 MB"),
    (3072, "3072 MB"),
    (4096, "4096 MB"),
];

/// Pilihan jumlah CPU core; 0 = otomatis dari profil host.
pub const CORE_CHOICES: &[(u32, &str)] = &[
    (0, "Auto (from host CPU)"),
    (2, "2 cores"),
    (4, "4 cores"),
    (6, "6 cores"),
    (8, "8 cores"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Orientation {
    Portrait,
    Landscape,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GpuMode {
    /// Ikuti default platform (host di Windows, auto di platform lain).
    Default,
    Host,
    Auto,
    Software,
    SwiftShader,
    Swangle,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub show_logs: bool,
    pub auto_check_updates: bool,
    pub audio_output: bool,
    pub audio_input: bool,
    pub camera_back: bool,
    pub camera_front: bool,
    pub orientation: Orientation,
    /// Indeks ke [`RESOLUTIONS`].
    pub resolution: u32,
    pub gpu: GpuMode,
    /// 0 = otomatis.
    pub guest_ram_mb: u32,
    /// 0 = otomatis.
    pub cores: u32,
    pub quickboot: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: Theme::Dark,
            show_logs: true,
            auto_check_updates: true,
            audio_output: true,
            audio_input: false,
            camera_back: false,
            camera_front: false,
            orientation: Orientation::Portrait,
            resolution: 1,
            gpu: GpuMode::Default,
            guest_ram_mb: 0,
            cores: 0,
            quickboot: true,
        }
    }
}

impl Settings {
    pub fn is_light(&self) -> bool {
        self.theme == Theme::Light
    }

    /// Ukuran layar efektif (lebar, tinggi, dpi) setelah orientasi diterapkan.
    pub fn dimensions(&self) -> (u32, u32, u32) {
        let (w, h, d, _) = RESOLUTIONS
            .get(self.resolution as usize)
            .copied()
            .unwrap_or(RESOLUTIONS[1]);
        if self.orientation == Orientation::Landscape {
            (h, w, d)
        } else {
            (w, h, d)
        }
    }

    pub fn resolution_label(&self) -> &'static str {
        RESOLUTIONS
            .get(self.resolution as usize)
            .map(|r| r.3)
            .unwrap_or(RESOLUTIONS[1].3)
    }

    pub fn gpu_arg(&self) -> &'static str {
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
        match self.gpu {
            GpuMode::Default => {
                if cfg!(windows) {
                    "host"
                } else {
                    "auto"
                }
            }
            GpuMode::Host => "host",
            GpuMode::Auto => "auto",
            GpuMode::Software => "software",
            GpuMode::SwiftShader => "swiftshader",
            GpuMode::Swangle => "swangle",
        }
    }
}

pub fn settings_file(paths: &Paths) -> PathBuf {
    paths.state_dir().join("settings.json")
}

/// Baca pengaturan; bila file belum ada atau rusak, pakai default.
pub fn load(paths: &Paths) -> Settings {
    let file = settings_file(paths);
    fs::read_to_string(file)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(paths: &Paths, settings: &Settings) -> Result<()> {
    let file = settings_file(paths);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let text = serde_json::to_string_pretty(settings)?;
    fs::write(&file, text)
        .with_context(|| format!("could not save settings to {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tinyxdroid-settings-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn defaults_keep_portrait_and_audio_output_enabled() {
        let s = Settings::default();
        assert_eq!(s.dimensions(), (720, 1280, 320));
        assert!(s.audio_output);
        assert!(!s.audio_input);
        assert!(s.show_logs);
        assert!(!s.is_light());
    }

    #[test]
    fn landscape_swaps_dimensions() {
        let mut s = Settings::default();
        s.orientation = Orientation::Landscape;
        assert_eq!(s.dimensions(), (1280, 720, 320));
        s.resolution = 2;
        assert_eq!(s.dimensions(), (1920, 1080, 420));
    }

    #[test]
    fn save_and_load_roundtrip() {
        let root = temp_root("roundtrip");
        let p = Paths::with_root(&root);
        let mut s = Settings::default();
        s.theme = Theme::Light;
        s.show_logs = false;
        s.audio_output = false;
        s.audio_input = true;
        s.camera_back = true;
        s.orientation = Orientation::Landscape;
        s.resolution = 3;
        s.gpu = GpuMode::Auto;
        s.guest_ram_mb = 4096;
        s.cores = 6;
        s.quickboot = false;
        save(&p, &s).unwrap();
        assert!(settings_file(&p).is_file());
        assert_eq!(load(&p), s);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn broken_file_falls_back_to_defaults() {
        let root = temp_root("broken");
        let p = Paths::with_root(&root);
        fs::create_dir_all(p.state_dir()).unwrap();
        fs::write(settings_file(&p), "{not json").unwrap();
        assert_eq!(load(&p), Settings::default());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn gpu_arg_defaults_to_host_on_windows() {
        let s = Settings::default();
        if cfg!(windows) {
            assert_eq!(s.gpu_arg(), "host");
        } else {
            assert_eq!(s.gpu_arg(), "auto");
        }
        let mut software = Settings::default();
        software.gpu = GpuMode::Software;
        assert_eq!(software.gpu_arg(), "software");
    }
}
