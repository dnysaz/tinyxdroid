//! Bootstrap runtime: unduh, verifikasi SHA-1, ekstrak.
//!
//! Komponen diunduh dari manifest tertanam ke `paths.downloads()`, diverifikasi,
//! diekstrak ke root runtime, lalu diberi marker `.components/<id>.ok`.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use sha1::{Digest, Sha1};

use crate::manifest::{Component, RuntimeManifest};
use crate::paths::Paths;
use crate::report::Reporter;
use crate::util::human_bytes;

/// Apakah komponen sudah terpasang: marker ada, isinya cocok dengan manifest
/// saat ini (SHA-1/ukuran/tujuan/probe), DAN file probe ada.
pub fn is_installed(paths: &Paths, c: &Component) -> bool {
    if !c.probe_path(&paths.root).is_file() {
        return false;
    }
    fs::read_to_string(paths.marker(&c.id))
        .map(|s| s == c.fingerprint())
        .unwrap_or(false)
}

/// Bersihkan artefak runtime lama: system image versi sebelumnya dan file
/// unduhan yang tidak lagi dirujuk manifest. Dipanggil sebelum mengunduh
/// komponen yang belum terpasang supaya ruang disk tidak menumpuk.
pub fn cleanup_obsolete(paths: &Paths, manifest: &RuntimeManifest, reporter: &Reporter) -> Result<()> {
    if let Some(sys) = manifest.components.iter().find(|c| c.id == "system-image") {
        let expected = Path::new(&sys.dest)
            .components()
            .nth(1)
            .map(|c| c.as_os_str().to_os_string());
        let root = paths.root.join("system-images");
        if let (Some(expected), Ok(rd)) = (expected, fs::read_dir(&root)) {
            for entry in rd.flatten() {
                if entry.file_name() == expected {
                    continue;
                }
                let p = entry.path();
                let result = if p.is_dir() {
                    fs::remove_dir_all(&p)
                } else {
                    fs::remove_file(&p)
                };
                match result {
                    Ok(()) => reporter.log(format!(
                        "Cleaning old system image: {}",
                        p.display()
                    )),
                    Err(e) if p.exists() => reporter.log(format!(
                        "Warning: failed to clean old system image {}: {e}",
                        p.display()
                    )),
                    Err(_) => {}
                }
            }
        }
    }

    let keep: HashSet<String> = manifest
        .components
        .iter()
        .flat_map(|c| {
            let name = c.file_name();
            [name.clone(), format!("{name}.part")]
        })
        .collect();
    if let Ok(rd) = fs::read_dir(paths.downloads()) {
        for entry in rd.flatten() {
            if keep.contains(&entry.file_name().to_string_lossy().into_owned()) {
                continue;
            }
            let p = entry.path();
            if p.is_file() && fs::remove_file(&p).is_ok() {
                reporter.log(format!("Removing old download: {}", p.display()));
            }
        }
    }
    Ok(())
}

/// Pastikan semua komponen runtime tersedia. Komponen yang sudah terpasang
/// dilewati; unduhan yang terputus dilanjutkan dari file `.part`.
pub fn ensure_runtime(paths: &Paths, reporter: &Reporter) -> Result<()> {
    let manifest = RuntimeManifest::embedded()?;
    let missing: Vec<&Component> = manifest
        .components
        .iter()
        .filter(|c| !is_installed(paths, c))
        .collect();
    if missing.is_empty() {
        cleanup_obsolete(paths, &manifest, reporter)?;
        return Ok(());
    }

    // Update/instal ulang: hentikan emulator & adb server lama yang masih
    // memegang file runtime (Windows mengunci .exe/system.img yang sedang
    // dipakai). Tanpa ini ekstraksi gagal dengan os error 32.
    stop_runtime_processes(paths, reporter);
    cleanup_obsolete(paths, &manifest, reporter)?;

    fs::create_dir_all(paths.downloads())?;
    fs::create_dir_all(paths.marker_dir())?;
    fs::create_dir_all(paths.logs())?;

    let missing_bytes: u64 = missing.iter().map(|c| c.size).sum();
    reporter.log(format!(
        "Runtime is incomplete: {} component(s) must be downloaded ({}).",
        missing.len(),
        human_bytes(missing_bytes)
    ));
    reporter.log(format!("Runtime location: {}", paths.root.display()));
    reporter.log(
        "Components are downloaded from dl.google.com; by continuing, you agree to the Google SDK license.",
    );

    for c in missing {
        install_component(paths, c, reporter)
            .with_context(|| format!("failed to install component '{}'", c.id))?;
    }
    reporter.clear_progress();
    reporter.log("TinyXDroid runtime is ready.");
    Ok(())
}

/// Pasang satu komponen: unduh → verifikasi → ekstrak → marker.
pub fn install_component(paths: &Paths, c: &Component, reporter: &Reporter) -> Result<()> {
    fs::create_dir_all(paths.downloads())?;
    fs::create_dir_all(paths.marker_dir())?;

    // Marker lama tidak berlaku selama komponen dipasang ulang.
    let _ = fs::remove_file(paths.marker(&c.id));

    let zip_path = paths.downloads().join(c.file_name());
    reporter.log(format!("Preparing {} ({})...", c.title, human_bytes(c.size)));

    download_with_resume(c, &zip_path, reporter)?;

    reporter.progress(format!("Verifying {}", c.title), c.size, c.size);
    if let Err(err) = verify_file(&zip_path, c.size, &c.sha1) {
        let _ = fs::remove_file(&zip_path);
        return Err(err)
            .with_context(|| format!("verification failed for {}", zip_path.display()));
    }

    reporter.progress(format!("Extracting {}", c.title), 0, 0);
    let dest = paths.root.join(&c.dest);
    fs::create_dir_all(&dest)?;
    extract_zip(&zip_path, &dest, reporter)
        .with_context(|| format!("extraction failed for {}", zip_path.display()))?;

    if !c.probe_path(&paths.root).is_file() {
        bail!(
            "expected file not found after extraction: {}",
            c.probe_path(&paths.root).display()
        );
    }

    fs::write(paths.marker(&c.id), c.fingerprint())?;
    // Zip tidak dibutuhkan lagi setelah diekstrak (hemat ruang disk).
    let _ = fs::remove_file(&zip_path);
    reporter.log(format!("{} installed.", c.title));
    Ok(())
}

/// Agent HTTP yang dipakai untuk semua unduhan (HTTPS).
///
/// Penting: ureq 2.x TIDAK memakai backend TLS apa pun untuk `agent.get()`
/// kecuali fitur `tls` (rustls) aktif. Karena kita memakai native-tls
/// (schannel di Windows), connector-nya harus dipasang eksplisit di sini.
pub(crate) fn http_agent() -> ureq::Agent {
    let tls = native_tls::TlsConnector::builder()
        .build()
        .expect("failed to create TLS connector");
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(30))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(30))
        .user_agent(concat!("TinyXDroid/", env!("CARGO_PKG_VERSION")))
        .tls_connector(std::sync::Arc::new(tls))
        .build()
}

fn part_path(zip_path: &Path) -> std::path::PathBuf {
    let mut name = zip_path.as_os_str().to_os_string();
    name.push(".part");
    std::path::PathBuf::from(name)
}

fn download_with_resume(c: &Component, zip_path: &Path, reporter: &Reporter) -> Result<()> {
    // Zip lengkap dari percobaan sebelumnya (mis. ekstraksi gagal karena file
    // terkunci) dipakai ulang; tidak perlu mengunduh 2,5 GB lagi.
    if fs::metadata(zip_path)
        .map(|m| m.len() == c.size)
        .unwrap_or(false)
    {
        let _ = fs::remove_file(part_path(zip_path));
        return Ok(());
    }
    let _ = fs::remove_file(zip_path);
    let part = part_path(zip_path);
    let mut have = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if have > c.size {
        let _ = fs::remove_file(&part);
        have = 0;
    }

    // File .part sudah lengkap (mis. unduhan sebelumnya selesai tapi proses
    // terhenti sebelum verifikasi): langsung pakai.
    if have < c.size {
        let agent = http_agent();
        let mut req = agent.get(&c.url);
        if have > 0 {
            req = req.set("Range", &format!("bytes={have}-"));
        }
        reporter.progress(format!("Downloading {}", c.title), have, c.size);

        let resp = match req.call() {
            Ok(r) => r,
            Err(ureq::Error::Status(416, _)) => {
                // Range tidak bisa dipenuhi. Kalau .part sudah seukuran target,
                // anggap selesai; kalau tidak, mulai ulang dari nol.
                if have != c.size {
                    let _ = fs::remove_file(&part);
                    bail!(
                        "server refused to resume the download (HTTP 416) and the local file size does not match; run again to download from the start"
                    );
                }
                fs::rename(&part, zip_path)?;
                return Ok(());
            }
            Err(ureq::Error::Status(code, _)) => {
                bail!("server returned HTTP {code} while downloading {}", c.url)
            }
            Err(e) => {
                return Err(anyhow!("failed to download {}: {e}", c.url));
            }
        };

        let append = resp.status() == 206 && have > 0;
        let mut file = if append {
            OpenOptions::new().append(true).open(&part)?
        } else {
            have = 0;
            File::create(&part)?
        };

        let mut reader = resp.into_reader();
        let mut buf = vec![0u8; 256 * 1024];
        let mut done = have;
        loop {
            let n = reader
                .read(&mut buf)
                .with_context(|| format!("connection lost while downloading {} (can be resumed)", c.title))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
            done += n as u64;
            reporter.progress(format!("Downloading {}", c.title), done, c.size);
        }
        file.flush()?;
        drop(file);
    } else {
        reporter.progress(format!("Downloading {}", c.title), c.size, c.size);
    }

    let got = fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if got != c.size {
        bail!(
            "download size mismatch for {}: got {} bytes, expected {} bytes (run again to resume)",
            c.title,
            got,
            c.size
        );
    }

    if zip_path.exists() {
        let _ = fs::remove_file(zip_path);
    }
    fs::rename(&part, zip_path)?;
    Ok(())
}

/// Verifikasi ukuran + SHA-1 file.
pub fn verify_file(path: &Path, expected_size: u64, expected_sha1: &str) -> Result<()> {
    let meta = fs::metadata(path).with_context(|| format!("could not read {}", path.display()))?;
    if meta.len() != expected_size {
        bail!(
            "file size is {} bytes, expected {} bytes",
            meta.len(),
            expected_size
        );
    }
    let mut file = File::open(path)?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = format!("{:x}", hasher.finalize());
    if !digest.eq_ignore_ascii_case(expected_sha1) {
        bail!(
            "SHA-1 mismatch for {}: got {}, expected {}",
            path.display(),
            digest,
            expected_sha1
        );
    }
    Ok(())
}

/// Ekstrak zip ke `dest`, menolak entri yang keluar dari `dest` (zip slip).
pub fn extract_zip(zip_path: &Path, dest: &Path, reporter: &Reporter) -> Result<()> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("not a valid zip file: {}", zip_path.display()))?;
    let total = archive.len() as u64;
    fs::create_dir_all(dest)?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            bail!("unsafe zip entry (path traversal): {}", entry.name());
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out)?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut f = create_file_retry(&out).with_context(|| format!("failed to create {}", out.display()))?;
        let entry_name = entry.name().to_string();
        let entry_size = entry.size();
        #[cfg(unix)]
        let entry_mode = entry.unix_mode();
        let mut buf = vec![0u8; 1024 * 1024];
        let mut written = 0u64;
        let mut last_report = Instant::now() - Duration::from_secs(1);
        loop {
            let n = entry.read(&mut buf)?;
            if n == 0 {
                break;
            }
            f.write_all(&buf[..n])?;
            written += n as u64;
            // Entry besar (mis. system.img ±8,6 GB) butuh progress sendiri
            // supaya UI tidak terlihat diam selama ekstraksi.
            if entry_size >= 64 * 1024 * 1024 && last_report.elapsed() >= Duration::from_millis(500) {
                last_report = Instant::now();
                reporter.progress(format!("Extracting {entry_name}"), written, entry_size);
            }
        }
        drop(f);
        // macOS/Linux butuh bit executable dari zip (adb, emulator, qemu).
        #[cfg(unix)]
        if let Some(mode) = entry_mode {
            use std::os::unix::fs::PermissionsExt;
            let perms = fs::Permissions::from_mode(mode & 0o777);
            fs::set_permissions(&out, perms)
                .with_context(|| format!("failed to set permissions on {}", out.display()))?;
        }
        if i % 25 == 0 {
            reporter.progress(
                format!("Extracting {} ({i}/{total})", zip_path.file_name().unwrap_or_default().to_string_lossy()),
                i as u64,
                total,
            );
        }
    }
    reporter.progress("Extraction complete", total, total);
    Ok(())
}


/// Hentikan proses runtime lama (emulator, qemu, netsimd, adb server) supaya
/// file di folder runtime bisa ditimpa saat update. Di Windows file .exe yang
/// sedang berjalan terkunci (os error 32).
pub(crate) fn stop_runtime_processes(paths: &Paths, reporter: &Reporter) {
    #[cfg(windows)]
    {
        stop_runtime_processes_with(
            paths,
            reporter,
            winproc::runtime_processes,
            winproc::terminate,
        );
    }
    #[cfg(target_os = "macos")]
    {
        stop_runtime_processes_with(
            paths,
            reporter,
            macproc::runtime_processes,
            macproc::terminate,
        );
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (paths, reporter);
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn stop_runtime_processes_with(
    paths: &Paths,
    reporter: &Reporter,
    list: fn(&Path) -> Vec<u32>,
    terminate: fn(u32) -> bool,
) {
    let before = list(&paths.root);
    if before.is_empty() {
        return;
    }
    reporter.log("Stopping running emulator/adb before updating the runtime...");
    if paths.adb().is_file() {
        // Coba matikan emulator dengan rapi dulu (lewat console adb).
        let mut kill_emu = crate::util::hidden_command(paths.adb());
        kill_emu
            .args(["-s", "emulator-5554", "emu", "kill"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let _ = kill_emu.status();

        // Matikan adb server supaya adb tidak terkunci.
        let mut kill_server = crate::util::hidden_command(paths.adb());
        kill_server
            .arg("kill-server")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let _ = kill_server.status();
    }

    let wait_start = Instant::now();
    while wait_start.elapsed() < Duration::from_secs(8) && !list(&paths.root).is_empty() {
        std::thread::sleep(Duration::from_millis(250));
    }

    let leftover = list(&paths.root);
    let mut forced = 0usize;
    for pid in leftover {
        if terminate(pid) {
            forced += 1;
        }
    }
    if forced > 0 {
        reporter.log(format!(
            "Forcefully stopping {forced} old runtime process(es) so files can be replaced."
        ));
        let wait_start = Instant::now();
        while wait_start.elapsed() < Duration::from_secs(3) && !list(&paths.root).is_empty() {
            std::thread::sleep(Duration::from_millis(150));
        }
    }
    // Beri waktu OS melepas handle file.
    std::thread::sleep(Duration::from_millis(300));
}

/// Buat file tujuan; di Windows retry sebentar bila sharing violation (mis.
/// antivirus/handle proses yang baru ditutup).
fn create_file_retry(path: &Path) -> std::io::Result<File> {
    #[cfg(windows)]
    {
        for attempt in 0..10 {
            match File::create(path) {
                Ok(f) => return Ok(f),
                Err(e) if e.raw_os_error() == Some(32) && attempt < 9 => {
                    std::thread::sleep(Duration::from_millis(300));
                }
                Err(e) => return Err(e),
            }
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::Other,
            "file is still locked after several attempts",
        ))
    }
    #[cfg(not(windows))]
    {
        File::create(path)
    }
}

#[cfg(windows)]
mod winproc {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::{Path, PathBuf};

    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
        PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
    };

    fn process_path(pid: u32) -> Option<PathBuf> {
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut buf = [0u16; 32768];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
            CloseHandle(handle);
            if ok == 0 {
                return None;
            }
            Some(PathBuf::from(OsString::from_wide(&buf[..len as usize])))
        }
    }

    fn normalize(path: &Path) -> String {
        path.to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase()
    }

    fn is_runtime_exe(name: &str) -> bool {
        name.eq_ignore_ascii_case("adb.exe")
            || name.eq_ignore_ascii_case("emulator.exe")
            || name.eq_ignore_ascii_case("emulator-check.exe")
            || name.eq_ignore_ascii_case("netsimd.exe")
            || name.eq_ignore_ascii_case("crashpad_handler.exe")
            || name.to_ascii_lowercase().starts_with("qemu-system-")
    }

    /// PID proses yang executable-nya berada di bawah folder runtime.
    pub fn runtime_processes(root: &Path) -> Vec<u32> {
        let mut pids = Vec::new();
        let mut prefix = normalize(root);
        if !prefix.ends_with('\\') {
            prefix.push('\\');
        }
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE || snap.is_null() {
                return pids;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let pid = entry.th32ProcessID;
                    if pid != std::process::id() && pid != 0 {
                        if let Some(path) = process_path(pid) {
                            let name = path
                                .file_name()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            if is_runtime_exe(&name) && normalize(&path).starts_with(&prefix) {
                                pids.push(pid);
                            }
                        }
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        pids
    }

    pub fn terminate(pid: u32) -> bool {
        unsafe {
            let handle = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if handle.is_null() {
                return false;
            }
            let ok = TerminateProcess(handle, 1);
            CloseHandle(handle);
            ok != 0
        }
    }
}

#[cfg(target_os = "macos")]
mod macproc {
    use std::path::Path;

    fn normalize(path: &Path) -> String {
        path.to_string_lossy().trim_end_matches('/').to_lowercase()
    }

    /// PID proses yang command line-nya berada di bawah folder runtime.
    pub fn runtime_processes(root: &Path) -> Vec<u32> {
        let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        let mut prefix = normalize(&root);
        prefix.push('/');
        let Ok(out) = std::process::Command::new("ps")
            .args(["-axo", "pid=,command="])
            .stdin(std::process::Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&out.stdout);
        let mut pids = Vec::new();
        for line in text.lines() {
            let line = line.trim_start();
            let Some((pid_s, command)) = line.split_once(char::is_whitespace) else {
                continue;
            };
            let Ok(pid) = pid_s.parse::<u32>() else {
                continue;
            };
            if pid == 0 || pid == std::process::id() {
                continue;
            }
            if command.trim_start().to_lowercase().starts_with(&prefix) {
                pids.push(pid);
            }
        }
        pids
    }

    pub fn terminate(pid: u32) -> bool {
        std::process::Command::new("/bin/kill")
            .args(["-9", &pid.to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tinyxdroid-test-{tag}-{}-{}",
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
    fn verify_file_checks_size_and_sha1() {
        let dir = temp_dir("verify");
        let f = dir.join("hello.txt");
        fs::write(&f, b"hello").unwrap();
        // sha1("hello") = aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d
        verify_file(&f, 5, "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d").unwrap();
        verify_file(&f, 5, "AAF4C61DDCC5E8A2DABEDE0F3B482CD9AEA9434D").unwrap();
        assert!(verify_file(&f, 6, "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d").is_err());
        assert!(verify_file(&f, 5, "0000000000000000000000000000000000000000").is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    /// Regresi: build v0.1.0 lupa mengaktifkan backend TLS sehingga semua
    /// unduhan HTTPS gagal ("no TLS backend is configured"). Test ini memakai
    /// agent yang sama dengan downloader.
    /// Jalankan: `cargo test --no-default-features https_download -- --ignored`
    #[test]
    #[ignore]
    fn https_download_works() {
        let resp = http_agent()
            .get("https://dl.google.com/android/repository/platform-tools_r37.0.4-win.zip")
            .set("Range", "bytes=0-3")
            .call()
            .expect("HTTPS request should succeed (TLS backend active)");
        assert!(
            resp.status() == 206 || resp.status() == 200,
            "unexpected status: {}",
            resp.status()
        );
    }

    /// Uji end-to-end nyata: unduh komponen platform-tools dari Google
    /// (8,2 MB), verifikasi SHA-1, ekstrak, lalu pastikan `adb.exe` ada.
    /// Jalankan: `cargo test --no-default-features downloads_and_extracts -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn downloads_and_extracts_platform_tools() {
        let root = temp_dir("e2e-platform-tools");
        let paths = Paths::with_root(&root);
        let manifest = RuntimeManifest::embedded().unwrap();
        let comp = manifest
            .components
            .iter()
            .find(|c| c.id == "platform-tools")
            .unwrap();
        install_component(&paths, comp, &Reporter::noop()).expect("download + extract should succeed");
        assert!(is_installed(&paths, comp));
        // Pakai probe path dari manifest (selalu "adb.exe" — manifest ini untuk
        // Windows), bukan paths.adb() yang nama exe-nya mengikuti OS host.
        assert!(
            comp.probe_path(&root).is_file(),
            "adb.exe not found after extraction"
        );
        assert!(
            !paths.downloads().join(comp.file_name()).exists(),
            "temporary zip should be removed after extraction"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn marker_fingerprint_controls_installed_state() {
        let dir = temp_dir("marker");
        let p = Paths::with_root(&dir);
        let manifest = RuntimeManifest::embedded().unwrap();
        let c = &manifest.components[0];
        let probe = c.probe_path(&dir);
        fs::create_dir_all(probe.parent().unwrap()).unwrap();
        fs::write(&probe, b"x").unwrap();
        fs::create_dir_all(p.marker_dir()).unwrap();
        // Old marker format ("ok\n") must trigger a reinstall.
        fs::write(p.marker(&c.id), "ok\n").unwrap();
        assert!(!is_installed(&p, c));
        fs::write(p.marker(&c.id), c.fingerprint()).unwrap();
        assert!(is_installed(&p, c));
        fs::remove_file(&probe).unwrap();
        assert!(!is_installed(&p, c));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cleanup_removes_old_system_images_and_downloads() {
        let dir = temp_dir("cleanup");
        let p = Paths::with_root(&dir);
        let old = dir.join("system-images/android-30/google_apis/x86_64");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("system.img"), b"old").unwrap();
        let cur = dir.join("system-images/android-37.2/google_apis/x86_64");
        fs::create_dir_all(&cur).unwrap();
        fs::write(cur.join("system.img"), b"cur").unwrap();
        fs::create_dir_all(p.downloads()).unwrap();
        fs::write(p.downloads().join("old.zip"), b"x").unwrap();
        let m = RuntimeManifest::embedded().unwrap();
        let keep = p.downloads().join(m.components[0].file_name());
        fs::write(&keep, b"y").unwrap();

        cleanup_obsolete(&p, &m, &Reporter::noop()).unwrap();
        assert!(!dir.join("system-images/android-30").exists());
        assert!(cur.join("system.img").is_file());
        assert!(!p.downloads().join("old.zip").exists());
        assert!(keep.is_file());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reuses_completed_zip_when_size_matches() {
        let dir = temp_dir("reuse-zip");
        let p = Paths::with_root(&dir);
        let zip = p.downloads().join("fake.zip");
        fs::create_dir_all(p.downloads()).unwrap();
        fs::write(&zip, b"abcde").unwrap();
        let c: Component = serde_json::from_str(
            r#"{"id":"x","title":"x","url":"https://example.invalid/fake.zip","sha1":"0000000000000000000000000000000000000000","size":5,"dest":"","probe":"x"}"#,
        )
        .unwrap();
        // Size cocok & URL tidak bisa dijangkau: harus memakai file yang ada.
        download_with_resume(&c, &zip, &Reporter::noop()).unwrap();
        assert_eq!(fs::read(&zip).unwrap(), b"abcde");
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn extract_zip_preserves_executable_permission() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("unzip-mode");
        let zip_path = dir.join("bin.zip");
        {
            let mut w = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            w.start_file("bin/tool", opts).unwrap();
            w.write_all(b"#!/bin/sh\n").unwrap();
            w.finish().unwrap();
        }
        let dest = dir.join("out");
        extract_zip(&zip_path, &dest, &Reporter::noop()).unwrap();
        let mode = fs::metadata(dest.join("bin/tool")).unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0, "executable bit missing: mode={mode:o}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn extract_zip_writes_nested_files() {
        let dir = temp_dir("unzip");
        let zip_path = dir.join("sample.zip");
        {
            let mut w = zip::ZipWriter::new(File::create(&zip_path).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("a/b.txt", opts).unwrap();
            w.write_all(b"halo").unwrap();
            w.start_file("root.txt", opts).unwrap();
            w.write_all(b"root").unwrap();
            w.finish().unwrap();
        }
        let dest = dir.join("out");
        extract_zip(&zip_path, &dest, &Reporter::noop()).unwrap();
        assert_eq!(fs::read_to_string(dest.join("a/b.txt")).unwrap(), "halo");
        assert_eq!(fs::read_to_string(dest.join("root.txt")).unwrap(), "root");
        let _ = fs::remove_dir_all(&dir);
    }
}
