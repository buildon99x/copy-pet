//! Synthetic acceptance helper: hold only the Windows clipboard lock, never
//! inspect or replace its payload. Ready/release files coordinate an actual
//! GUI retry test; a deadline guarantees release even if the driver stops.
#[cfg(windows)]
fn main() {
    use std::{path::PathBuf, ptr::null_mut, time::{Duration, Instant}};
    use windows_sys::Win32::{System::DataExchange::{CloseClipboard, OpenClipboard}, UI::WindowsAndMessaging::*};
    let dir = PathBuf::from(std::env::args().nth(1).expect("pass a new acceptance directory"));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(!dir.join("ready").exists() && !dir.join("release").exists(), "use a fresh directory");
    // SAFETY: a system-class message-only window owns this thread's read lock.
    unsafe {
        let class: Vec<u16> = "STATIC".encode_utf16().chain(Some(0)).collect();
        let owner = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), 0, 0, 0, 0, 0,
            HWND_MESSAGE, null_mut(), null_mut(), std::ptr::null());
        assert!(!owner.is_null());
        let start = Instant::now();
        while OpenClipboard(owner) == 0 {
            assert!(start.elapsed() < Duration::from_secs(5), "clipboard already busy");
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::write(dir.join("ready"), b"lock held; payload untouched").unwrap();
        while !dir.join("release").exists() && start.elapsed() < Duration::from_secs(30) {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(CloseClipboard(), 0);
        DestroyWindow(owner);
        std::fs::write(dir.join("closed"), b"lock released").unwrap();
    }
}

#[cfg(not(windows))]
fn main() { eprintln!("Windows clipboard contention helper"); }
