//! Fokuskan jendela emulator setelah aplikasi diluncurkan (Windows).

/// Cari jendela terlihat yang judulnya mengandung `needle` (mis. nama AVD
/// `tinyxdroid`) lalu bawa ke depan. Mengembalikan `true` bila berhasil.
#[cfg(windows)]
pub fn focus_emulator(needle: &str) -> bool {
    use windows_sys::Win32::Foundation::{HWND, LPARAM, TRUE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, IsWindowVisible, SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    struct Search {
        needle: Vec<u16>,
        found: HWND,
        _marker: std::marker::PhantomData<*mut ()>, // jangan diasumsikan Send
    }

    fn overlaps_ignore_case(haystack: &[u16], needle: &[u16]) -> bool {
        if needle.is_empty() || needle.len() > haystack.len() {
            return false;
        }
        haystack.windows(needle.len()).any(|window| {
            window.iter().zip(needle).all(|(a, b)| {
                // Judul jendela & nama AVD ASCII; bandingkan lower-case aman.
                (*a as u8).to_ascii_lowercase() == (*b as u8).to_ascii_lowercase()
            })
        })
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> i32 {
        let search = &mut *(lparam as *mut Search);
        if IsWindowVisible(hwnd) == 0 {
            return TRUE;
        }
        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 && overlaps_ignore_case(&buf[..len as usize], &search.needle) {
            search.found = hwnd;
            return 0; // hentikan enumerasi
        }
        TRUE
    }

    let mut search = Search {
        needle: needle.encode_utf16().collect(),
        found: std::ptr::null_mut(),
        _marker: std::marker::PhantomData,
    };
    unsafe {
        EnumWindows(Some(enum_proc), &mut search as *mut Search as LPARAM);
        if search.found.is_null() {
            return false;
        }
        ShowWindow(search.found, SW_RESTORE);
        SetForegroundWindow(search.found) != 0
    }
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn focus_emulator(_needle: &str) -> bool {
    false
}
