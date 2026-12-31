//! Registrasi asosiasi file `.apk`.
//!
//! Windows: mendaftarkan TinyXDroid di HKCU (Open with + Capabilities) tanpa
//! hak admin. macOS: mendaftarkan app bundle ke LaunchServices lalu meminta
//! TinyXDroid menjadi handler default untuk UTI `com.tinyxdroid.apk`.

#[cfg(target_os = "macos")]
pub const APK_UTI: &str = "com.tinyxdroid.apk";
#[cfg(target_os = "macos")]
pub const BUNDLE_ID: &str = "com.dnysaz.tinyxdroid";

#[cfg(target_os = "macos")]
pub fn register() -> anyhow::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    register_exe(&exe)
}

#[cfg(target_os = "macos")]
pub fn register_exe(exe: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    use anyhow::{bail, Context};

    let app = exe
        .ancestors()
        .find(|p| p.extension().is_some_and(|e| e == "app"))
        .context("TinyXDroid is not running from a .app bundle")?
        .to_path_buf();
    let lsregister = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
    if std::path::Path::new(lsregister).is_file() {
        let _ = std::process::Command::new(lsregister)
            .arg("-f")
            .arg(&app)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let status = mac_ls::set_default_handler(APK_UTI, BUNDLE_ID);
    if status != 0 {
        bail!(
            "macOS could not set TinyXDroid as the default .apk handler (LaunchServices status {status}); use Finder → Get Info → Open with → Change All instead"
        );
    }
    Ok(exe.to_path_buf())
}

#[cfg(target_os = "macos")]
pub fn unregister() {
    let _ = mac_ls::clear_default_handler(APK_UTI);
}

#[cfg(target_os = "macos")]
mod mac_ls {
    use std::ffi::{c_void, CString};

    type CFStringRef = *const c_void;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const i8,
            encoding: u32,
        ) -> CFStringRef;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn LSSetDefaultRoleHandlerForContentType(
            content_type: CFStringRef,
            role: u32,
            handler: CFStringRef,
        ) -> i32;
    }

    const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const LS_ROLES_ALL: u32 = 0xFFFF_FFFF;

    fn cfstr(s: &str) -> Option<CFStringRef> {
        let c = CString::new(s).ok()?;
        let cf = unsafe {
            CFStringCreateWithCString(std::ptr::null(), c.as_ptr(), CF_STRING_ENCODING_UTF8)
        };
        if cf.is_null() {
            None
        } else {
            Some(cf)
        }
    }

    pub fn set_default_handler(uti: &str, bundle_id: &str) -> i32 {
        let Some(content_type) = cfstr(uti) else {
            return -1;
        };
        let Some(handler) = cfstr(bundle_id) else {
            unsafe { CFRelease(content_type) };
            return -1;
        };
        let status = unsafe {
            LSSetDefaultRoleHandlerForContentType(content_type, LS_ROLES_ALL, handler)
        };
        unsafe {
            CFRelease(content_type);
            CFRelease(handler);
        }
        status
    }

    pub fn clear_default_handler(uti: &str) -> i32 {
        let Some(content_type) = cfstr(uti) else {
            return -1;
        };
        let status = unsafe {
            LSSetDefaultRoleHandlerForContentType(
                content_type,
                LS_ROLES_ALL,
                std::ptr::null(),
            )
        };
        unsafe { CFRelease(content_type) };
        status
    }
}

#[cfg(windows)]
pub fn register() -> anyhow::Result<std::path::PathBuf> {
    let exe = std::env::current_exe()?;
    register_exe(&exe)
}

/// Daftarkan asosiasi `.apk` untuk path exe tertentu (dipakai installer agar
/// asosiasi menunjuk ke exe yang sudah terpasang, bukan ke file di Downloads).
#[cfg(windows)]
pub fn register_exe(exe: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    use anyhow::Context;
    use winreg::enums::*;
    use winreg::RegKey;

    let exe = exe.to_path_buf();
    let exe_str = exe.to_string_lossy().to_string();
    let exe_name = exe
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "tinyxdroid.exe".to_string());
    let command = format!("\"{exe_str}\" \"%1\"");

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);

    // 1. ProgID: TinyXDroid.APK
    let (prog_id, _) = hkcu
        .create_subkey(r"Software\Classes\TinyXDroid.APK")
        .context("failed to create ProgID TinyXDroid.APK")?;
    prog_id.set_value("", &"Android Package (APK)")?;
    let (icon, _) = hkcu.create_subkey(r"Software\Classes\TinyXDroid.APK\DefaultIcon")?;
    icon.set_value("", &format!("\"{exe_str}\",0"))?;
    let (cmd, _) = hkcu.create_subkey(r"Software\Classes\TinyXDroid.APK\shell\open\command")?;
    cmd.set_value("", &command)?;

    // 2. Daftarkan ProgID di .apk (Open with)
    let (open_with_progids, _) = hkcu
        .create_subkey(r"Software\Classes\.apk\OpenWithProgids")
        .context("failed to open .apk\\OpenWithProgids (HKCU required)")?;
    open_with_progids.set_value("TinyXDroid.APK", &"")?;

    // 3. Daftarkan exe di .apk\OpenWithList
    let (open_with_list, _) = hkcu.create_subkey(r"Software\Classes\.apk\OpenWithList")?;
    open_with_list.set_value(&exe_name, &"")?;

    // 4. Applications\<exe> (untuk "Open with" klasik & drag ke exe)
    let app_key = format!(r"Software\Classes\Applications\{exe_name}");
    let (app, _) = hkcu.create_subkey(&app_key)?;
    app.set_value("", &"TinyXDroid")?;
    app.set_value("FriendlyAppName", &"TinyXDroid")?;
    let (app_cmd, _) = hkcu.create_subkey(format!(r"{app_key}\shell\open\command"))?;
    app_cmd.set_value("", &command)?;
    let (app_types, _) = hkcu.create_subkey(format!(r"{app_key}\SupportedTypes"))?;
    app_types.set_value(".apk", &"")?;

    // 5. Capabilities → muncul di Settings → Default apps
    let (caps, _) = hkcu.create_subkey(r"Software\TinyXDroid\Capabilities")?;
    caps.set_value("ApplicationName", &"TinyXDroid")?;
    caps.set_value(
        "ApplicationDescription",
        &"Run Android apps (.apk) on Windows",
    )?;
    let (file_assoc, _) = hkcu.create_subkey(r"Software\TinyXDroid\Capabilities\FileAssociations")?;
    file_assoc.set_value(".apk", &"TinyXDroid.APK")?;
    let (registered, _) = hkcu.create_subkey(r"Software\RegisteredApplications")?;
    registered.set_value("TinyXDroid", &r"Software\TinyXDroid\Capabilities")?;

    Ok(exe)
}

#[cfg(windows)]
pub fn unregister() {
    use winreg::enums::*;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey_with_flags(
        r"Software\Classes\.apk\OpenWithProgids",
        KEY_SET_VALUE,
    ) {
        let _ = key.delete_value("TinyXDroid.APK");
    }
    if let Ok(key) = hkcu.open_subkey_with_flags(
        r"Software\Classes\.apk\OpenWithList",
        KEY_SET_VALUE,
    ) {
        let _ = key.delete_value("tinyxdroid.exe");
    }
    let _ = hkcu.delete_subkey_all(r"Software\Classes\TinyXDroid.APK");
    let _ = hkcu.delete_subkey_all(r"Software\Classes\Applications\tinyxdroid.exe");
    if let Ok(key) = hkcu.open_subkey_with_flags(r"Software\RegisteredApplications", KEY_SET_VALUE) {
        let _ = key.delete_value("TinyXDroid");
    }
    let _ = hkcu.delete_subkey_all(r"Software\TinyXDroid");
}

#[cfg(not(any(windows, target_os = "macos")))]
#[allow(dead_code)]
pub fn register() -> anyhow::Result<std::path::PathBuf> {
    anyhow::bail!(".apk file association is only supported when TinyXDroid runs on Windows or macOS")
}

#[cfg(not(any(windows, target_os = "macos")))]
#[allow(dead_code)]
pub fn register_exe(_exe: &std::path::Path) -> anyhow::Result<std::path::PathBuf> {
    anyhow::bail!(".apk file association is only supported when TinyXDroid runs on Windows or macOS")
}

#[cfg(not(any(windows, target_os = "macos")))]
#[allow(dead_code)]
pub fn unregister() {}
