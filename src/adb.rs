//! Wrapper tipis di atas `adb.exe` (dari platform-tools).

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};

use crate::paths::Paths;
use crate::report::Reporter;
use crate::util::{first_line, hidden_command};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: String,
}

pub struct Adb<'a> {
    paths: &'a Paths,
    serial: Option<String>,
}

impl<'a> Adb<'a> {
    pub fn new(paths: &'a Paths) -> Self {
        Self { paths, serial: None }
    }

    pub fn with_serial(paths: &'a Paths, serial: &str) -> Self {
        Self {
            paths,
            serial: Some(serial.to_string()),
        }
    }

    fn command<I, S>(&self, args: I) -> Result<Command>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        if !self.paths.adb().is_file() {
            bail!(
                "adb not found at {} (runtime is not installed)",
                self.paths.adb().display()
            );
        }
        let mut cmd = hidden_command(&self.paths.adb());
        if let Some(serial) = &self.serial {
            cmd.arg("-s").arg(serial);
        }
        cmd.args(args);
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Ok(cmd)
    }

    pub fn run(&self, args: &[&str]) -> Result<Output> {
        let mut cmd = self.command(args)?;
        cmd.output()
            .with_context(|| format!("failed to run adb {}", args.join(" ")))
    }

    pub fn run_ok(&self, args: &[&str]) -> Result<String> {
        let out = self.run(args)?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if !out.status.success() {
            bail!("adb {} failed: {}", args.join(" "), combine(&stdout, &stderr));
        }
        Ok(stdout)
    }

    /// Nyalakan daemon adb (stdio ke null supaya tidak menggantung di Windows).
    pub fn start_server(&self) -> Result<()> {
        if !self.paths.adb().is_file() {
            bail!(
                "adb not found at {} (runtime is not installed)",
                self.paths.adb().display()
            );
        }
        let mut cmd = hidden_command(&self.paths.adb());
        cmd.arg("start-server")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let status = cmd.status().context("failed to run adb start-server")?;
        if !status.success() {
            bail!("adb start-server exited with status {status}");
        }
        Ok(())
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        let out = self.run(&["devices"])?;
        if !out.status.success() {
            bail!(
                "adb devices failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
        Ok(parse_devices(&String::from_utf8_lossy(&out.stdout)))
    }

    pub fn shell(&self, command: &str) -> Result<String> {
        self.run_ok(&["shell", command])
    }

    pub fn getprop(&self, key: &str) -> Result<String> {
        self.shell(&format!("getprop {key}"))
    }

    /// `adb install -r -g --user 0 <apk>`.
    pub fn install(&self, apk: &Path) -> Result<String> {
        let mut cmd = self.command(["install", "-r", "-g", "--user", "0"])?;
        cmd.arg(apk);
        let out = cmd
            .output()
            .context("failed to run adb install")?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let combined = combine(&stdout, &stderr);
        if !out.status.success()
            || stdout.contains("Failure")
            || stderr.contains("Failure")
            || combined.contains("INSTALL_FAILED")
        {
            bail!("APK install failed: {combined}");
        }
        if !combined.contains("Success") {
            bail!("APK install not confirmed: {combined}");
        }
        Ok(stdout)
    }

    /// Daftar package terpasang (`pm list packages [-3]`).
    pub fn packages(&self, third_party_only: bool) -> Result<BTreeSet<String>> {
        let cmd = if third_party_only {
            "pm list packages -3"
        } else {
            "pm list packages"
        };
        let text = self.shell(cmd)?;
        Ok(parse_packages(&text))
    }

    /// Cari activity peluncur via PackageManager.
    pub fn resolve_activity(&self, package: &str) -> Result<Option<String>> {
        let out = self.run(&["shell", "cmd", "package", "resolve-activity", "--brief", package])?;
        if !out.status.success() {
            return Ok(None);
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(parse_resolve_activity(&text))
    }

    /// `am start -W -n <component>`; mengembalikan output bila sukses.
    pub fn am_start(&self, component: &str) -> Result<String> {
        let out = self.run(&["shell", "am", "start", "-W", "-n", component])?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let combined = combine(&stdout, &stderr);
        let lower = combined.to_ascii_lowercase();
        if !out.status.success()
            || combined.contains("Error:")
            || combined.contains("Exception")
            || lower.contains("does not exist")
        {
            bail!("am start failed for {component}: {combined}");
        }
        Ok(combined)
    }

    /// Fallback peluncuran via monkey (tidak butuh nama activity).
    pub fn monkey_launch(&self, package: &str) -> Result<()> {
        let out = self.run(&[
            "shell",
            "monkey",
            "-p",
            package,
            "-c",
            "android.intent.category.LAUNCHER",
            "1",
        ])?;
        let combined = combine(
            &String::from_utf8_lossy(&out.stdout),
            &String::from_utf8_lossy(&out.stderr),
        );
        if !out.status.success() || !combined.contains("Events injected: 1") {
            bail!("monkey failed to launch {package}: {}", first_line(&combined));
        }
        Ok(())
    }

    /// Tunggu `sys.boot_completed=1`.
    pub fn wait_boot(&self, timeout: Duration, reporter: &Reporter) -> Result<()> {
        let start = Instant::now();
        let mut last_log = Instant::now() - Duration::from_secs(60);
        loop {
            let booted = self
                .getprop("sys.boot_completed")
                .map(|v| v.trim() == "1")
                .unwrap_or(false);
            if booted {
                let secs = start.elapsed().as_secs_f32();
                reporter.log(format!("Android finished booting in {secs:.1} seconds."));
                return Ok(());
            }
            if start.elapsed() >= timeout {
                bail!(
                    "timed out waiting for Android to finish booting ({} seconds). Check the emulator log if the problem continues.",
                    timeout.as_secs()
                );
            }
            if last_log.elapsed() >= Duration::from_secs(5) {
                last_log = Instant::now();
                reporter.progress(
                    format!("Waiting for Android to finish booting... ({}s)", start.elapsed().as_secs()),
                    0,
                    0,
                );
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
    }

    /// Matikan emulator dengan rapi (snapshot quickboot tersimpan).
    pub fn emu_kill(&self) -> Result<()> {
        let _ = self.run(&["emu", "kill"])?;
        Ok(())
    }
}

pub fn combine(stdout: &str, stderr: &str) -> String {
    let a = stdout.trim();
    let b = stderr.trim();
    match (a.is_empty(), b.is_empty()) {
        (true, true) => String::new(),
        (false, true) => a.to_string(),
        (true, false) => b.to_string(),
        (false, false) => format!("{a}\n{b}"),
    }
}

pub fn parse_devices(output: &str) -> Vec<Device> {
    let mut devices = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty()
            || line.starts_with("List of devices")
            || line.starts_with('*')
            || line.starts_with("adb ")
        {
            continue;
        }
        let mut parts = line.split_whitespace();
        if let (Some(serial), Some(state)) = (parts.next(), parts.next()) {
            devices.push(Device {
                serial: serial.to_string(),
                state: state.to_string(),
            });
        }
    }
    devices
}

pub fn parse_resolve_activity(output: &str) -> Option<String> {
    output
        .lines()
        .map(str::trim)
        .filter(|line| {
            !line.is_empty()
                && !line.contains(char::is_whitespace)
                && line.contains('/')
                && !line.contains('=')
        })
        .filter(|line| !line.contains("Error"))
        .next_back()
        .map(|s| s.to_string())
}

pub fn parse_packages(output: &str) -> BTreeSet<String> {
    output
        .lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix("package:"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// Cari activity dengan retry singkat (PackageManager kadang butuh waktu
/// sesaat setelah install).
pub fn resolve_with_retry(adb: &Adb<'_>, package: &str, attempts: u32) -> Option<String> {
    for attempt in 0..attempts {
        if let Ok(Some(component)) = adb.resolve_activity(package) {
            // Pastikan hasilnya memang milik package yang diminta.
            if component.starts_with(&format!("{package}/")) {
                return Some(component);
            }
        }
        if attempt + 1 < attempts {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_adb_devices() {
        let out = "* daemon not running; starting now at tcp:5037\n\
                   * daemon started successfully\n\
                   List of devices attached\n\
                   emulator-5554\tdevice\n\
                   emulator-5556\toffline\n\
                   192.168.1.5:5555\tdevice\n\
                   \n";
        let devs = parse_devices(out);
        assert_eq!(devs.len(), 3);
        assert_eq!(devs[0], Device { serial: "emulator-5554".into(), state: "device".into() });
        assert_eq!(devs[1].state, "offline");
        assert_eq!(devs[2].serial, "192.168.1.5:5555");
    }

    #[test]
    fn parses_resolve_activity_output() {
        let out = "priority=0 preferredOrder=0 match=0x108000 specificIndex=-1 isDefault=true\n\
                   org.fdroid.fdroid/.views.main.MainActivity\n";
        assert_eq!(
            parse_resolve_activity(out).as_deref(),
            Some("org.fdroid.fdroid/.views.main.MainActivity")
        );
        assert_eq!(
            parse_resolve_activity("org.example/.MainActivity\n").as_deref(),
            Some("org.example/.MainActivity")
        );
        assert_eq!(parse_resolve_activity("No activity found\n"), None);
        assert_eq!(parse_resolve_activity(""), None);
    }

    #[test]
    fn parses_packages() {
        let out = "package:com.android.settings\npackage:org.fdroid.fdroid\npackage:\n";
        let pkgs = parse_packages(out);
        assert_eq!(pkgs.len(), 2);
        assert!(pkgs.contains("org.fdroid.fdroid"));
    }
}
