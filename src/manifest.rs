//! Manifest komponen runtime yang ditanam (embedded) di dalam exe.
//!
//! Semua komponen diunduh langsung dari server Google (`dl.google.com`) saat
//! first-run. Dengan mengunduh, pengguna menyetujui lisensi Google SDK yang
//! berlaku untuk masing-masing komponen.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context};
use serde::Deserialize;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
pub const EMBEDDED_MANIFEST: &str = include_str!("../assets/runtime-manifest-macos-arm64.json");
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
pub const EMBEDDED_MANIFEST: &str = include_str!("../assets/runtime-manifest-macos-x64.json");
#[cfg(not(target_os = "macos"))]
pub const EMBEDDED_MANIFEST: &str = include_str!("../assets/runtime-manifest.json");

#[derive(Debug, Clone, Deserialize)]
pub struct RuntimeManifest {
    pub schema: u32,
    pub components: Vec<Component>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Component {
    pub id: String,
    pub title: String,
    pub url: String,
    pub sha1: String,
    pub size: u64,
    /// Folder tujuan relatif terhadap root runtime (`""` = root).
    pub dest: String,
    /// File yang harus ada setelah ekstraksi, relatif terhadap `dest`.
    pub probe: String,
}

impl RuntimeManifest {
    pub fn embedded() -> anyhow::Result<Self> {
        Self::from_json(EMBEDDED_MANIFEST)
    }

    pub fn from_json(s: &str) -> anyhow::Result<Self> {
        let m: Self = serde_json::from_str(s).context("invalid runtime manifest")?;
        if m.schema != 1 {
            bail!("manifest schema {} is not supported (must be 1)", m.schema);
        }
        if m.components.is_empty() {
            bail!("runtime manifest has no components");
        }
        for c in &m.components {
            if c.sha1.len() != 40 || !c.sha1.chars().all(|ch| ch.is_ascii_hexdigit()) {
                bail!("invalid sha1 for component '{}'", c.id);
            }
            if c.size == 0 {
                bail!("invalid size for component '{}'", c.id);
            }
            if !c.url.starts_with("https://") {
                bail!("component url '{}' must be https", c.id);
            }
        }
        Ok(m)
    }

    #[allow(dead_code)] // dipakai test & rencana tampilan ukuran di GUI
    pub fn total_size(&self) -> u64 {
        self.components.iter().map(|c| c.size).sum()
    }
}

impl Component {
    /// Identitas komponen (SHA-1, ukuran, tujuan, probe) yang ditulis ke marker
    /// instalasi. Bila manifest berubah, marker lama tidak dianggap cocok lagi
    /// sehingga komponen otomatis diunduh ulang saat update.
    pub fn fingerprint(&self) -> String {
        format!(
            "sha1={}\nsize={}\ndest={}\nprobe={}\n",
            self.sha1.to_ascii_lowercase(),
            self.size,
            self.dest,
            self.probe
        )
    }

    pub fn file_name(&self) -> String {
        self.url
            .rsplit('/')
            .next()
            .unwrap_or(&self.id)
            .to_string()
    }

    pub fn probe_path(&self, root: &Path) -> PathBuf {
        root.join(&self.dest).join(&self.probe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_manifest_is_valid() {
        let m = RuntimeManifest::embedded().unwrap();
        assert_eq!(m.schema, 1);
        assert_eq!(m.components.len(), 3);
        let ids: Vec<_> = m.components.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["platform-tools", "emulator", "system-image"]);
        assert!(m.total_size() > 2_500_000_000);
    }

    #[test]
    fn macos_manifests_are_valid_and_match_architecture() {
        let x64 = RuntimeManifest::from_json(include_str!(
            "../assets/runtime-manifest-macos-x64.json"
        ))
        .unwrap();
        let arm = RuntimeManifest::from_json(include_str!(
            "../assets/runtime-manifest-macos-arm64.json"
        ))
        .unwrap();
        let emu64 = x64.components.iter().find(|c| c.id == "emulator").unwrap();
        let emuarm = arm.components.iter().find(|c| c.id == "emulator").unwrap();
        assert!(emu64.url.contains("emulator-darwin_x64-"));
        assert!(emuarm.url.contains("emulator-darwin_aarch64-"));
        for m in [&x64, &arm] {
            let pt = m.components.iter().find(|c| c.id == "platform-tools").unwrap();
            assert!(pt.url.ends_with("platform-tools_r37.0.4-darwin.zip"));
            assert!(pt.probe_path(Path::new("/r")).ends_with("platform-tools/adb"));
        }
        let sys64 = x64.components.iter().find(|c| c.id == "system-image").unwrap();
        let sysarm = arm.components.iter().find(|c| c.id == "system-image").unwrap();
        assert_eq!(sys64.probe, "x86_64/system.img");
        assert_eq!(sysarm.probe, "arm64-v8a/system.img");
        assert!(sysarm.url.contains("arm64-v8a-37.2_r08.zip"));
    }

    #[test]
    fn component_paths() {
        let m = RuntimeManifest::embedded().unwrap();
        let pt = &m.components[0];
        let sys = &m.components[2];
        #[cfg(not(target_os = "macos"))]
        {
            assert_eq!(pt.file_name(), "platform-tools_r37.0.4-win.zip");
            assert!(pt.probe_path(Path::new("/r")).ends_with("platform-tools/adb.exe"));
            assert_eq!(sys.file_name(), "x86_64-37.2_r08.zip");
            assert!(sys
                .probe_path(Path::new("/r"))
                .ends_with("system-images/android-37.2/google_apis/x86_64/system.img"));
        }
        #[cfg(target_os = "macos")]
        {
            let abi = crate::paths::SYSTEM_IMAGE_ABI;
            assert_eq!(pt.file_name(), "platform-tools_r37.0.4-darwin.zip");
            assert!(pt.probe_path(Path::new("/r")).ends_with("platform-tools/adb"));
            assert_eq!(sys.file_name(), format!("{abi}-37.2_r08.zip"));
            assert!(sys.probe_path(Path::new("/r")).ends_with(&format!(
                "system-images/android-37.2/google_apis/{abi}/system.img"
            )));
        }
        assert!(sys.fingerprint().contains(&sys.sha1));
    }

    #[test]
    fn rejects_bad_manifest() {
        assert!(RuntimeManifest::from_json("{}").is_err());
        let bad = r#"{"schema":2,"components":[{"id":"x","title":"x","url":"https://x/y.zip","sha1":"0000000000000000000000000000000000000000","size":1,"dest":"","probe":"y"}]}"#;
        assert!(RuntimeManifest::from_json(bad).is_err());
        let bad_url = r#"{"schema":1,"components":[{"id":"x","title":"x","url":"http://x/y.zip","sha1":"0000000000000000000000000000000000000000","size":1,"dest":"","probe":"y"}]}"#;
        assert!(RuntimeManifest::from_json(bad_url).is_err());
    }
}
