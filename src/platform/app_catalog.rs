//! On-demand running application identities only. Discovery never reads window
//! titles, document contents or input. Each worker exits after one bounded scan;
//! one in-flight scan and one replaceable request are the entire work budget.
use crate::app_manager::CaptureApp;
use std::sync::mpsc::{self, Receiver, TryRecvError};

type Catalog = Result<Vec<CaptureApp>, ()>;
pub(super) struct AppCatalogWorker {
    active: Option<(u64, Receiver<Catalog>)>,
    pending: Option<u64>,
}

impl AppCatalogWorker {
    pub fn new() -> Self { Self { active: None, pending: None } }
    pub fn request(&mut self, id: u64) {
        if self.active.is_some() { self.pending = Some(id); }
        else { self.start(id); }
    }
    fn start(&mut self, id: u64) {
        let (tx, rx) = mpsc::sync_channel(1);
        if std::thread::Builder::new().name("app-catalog".into()).spawn(move || {
            let _ = tx.send(discover());
        }).is_ok() { self.active = Some((id, rx)); }
        else {
            // A closed channel produces the same explicit unavailable result.
            self.active = Some((id, rx));
        }
    }
    pub fn cancel_pending(&mut self) { self.pending = None; }
    pub fn poll(&mut self) -> Option<(u64, Catalog)> {
        let (id, rx) = self.active.as_ref()?;
        let result = match rx.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Disconnected) => Err(()),
            Err(TryRecvError::Empty) => return None,
        };
        let id = *id;
        self.active = None;
        if let Some(next) = self.pending.take() { self.start(next); }
        Some((id, result))
    }
}

const MAX_APPS: usize = 256;
const MAX_WINDOWS: usize = 1024;
const MAX_NAME_BYTES: usize = 512;

fn insert(apps: &mut Vec<CaptureApp>, source: String, name: String) {
    static OWN: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let own = OWN.get_or_init(|| std::env::current_exe().ok()
        .and_then(|path| path.file_stem().and_then(|value| value.to_str()).map(str::to_owned))
        .unwrap_or_default());
    if !own.is_empty() && crate::clipboard::eq_ci(own, &source) { return; }

    if apps.len() >= MAX_APPS || source.is_empty() || name.is_empty()
        || source.len() > MAX_NAME_BYTES || name.len() > MAX_NAME_BYTES
        || source.chars().any(char::is_control) || name.chars().any(char::is_control)
        || apps.iter().any(|app| crate::clipboard::eq_ci(&app.source, &source)) { return; }
    apps.push(CaptureApp { source, name });
}

fn ordered(mut apps: Vec<CaptureApp>) -> Catalog {
    apps.sort_by_cached_key(|app| app.name.to_lowercase());
    Ok(apps)
}

#[cfg(windows)]
fn discover() -> Catalog {
    use windows_sys::Win32::{Foundation::*, System::Threading::*, UI::WindowsAndMessaging::*};
    struct Scan { apps: Vec<CaptureApp>, visited: usize, stopped: bool, deadline: std::time::Instant }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: EnumWindows invokes synchronously with our live local Scan.
        let scan = &mut *(data as *mut Scan);
        scan.visited += 1;
        if scan.visited > MAX_WINDOWS || scan.apps.len() >= MAX_APPS
            || std::time::Instant::now() >= scan.deadline { scan.stopped = true; return 0; }
        if IsWindowVisible(hwnd) == 0 { return 1; }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == std::process::id() { return 1; }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() { return 1; }
        let mut path = [0u16; 1024];
        let mut size = path.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if ok != 0 {
            if let Some(source) = super::win_privacy::app_name(&String::from_utf16_lossy(&path[..size as usize])) {
                insert(&mut scan.apps, source.clone(), source);
            }
        }
        1
    }
    let mut scan = Scan { apps: Vec::new(), visited: 0, stopped: false,
        deadline: std::time::Instant::now() + std::time::Duration::from_millis(500) };
    // SAFETY: callback observes process metadata only and retains no HWND/path.
    let ok = unsafe { EnumWindows(Some(visit), &mut scan as *mut Scan as LPARAM) };
    if ok == 0 && !scan.stopped { Err(()) } else { ordered(scan.apps) }
}

#[cfg(target_os = "macos")]
#[allow(unexpected_cfgs)]
fn discover() -> Catalog {
    use super::mac_util::Id;
    use objc::{class, msg_send, sel, sel_impl};
    // Apple documents runningApplications as callable from any thread and
    // NSRunningApplication properties as atomic/thread safe. Only localizedName
    // is retained, matching mac_clipboard's capture-source identity.
    // https://developer.apple.com/documentation/appkit/nsworkspace/runningapplications
    unsafe {
        let pool: Id = msg_send![class!(NSAutoreleasePool), new];
        let workspace: Id = msg_send![class!(NSWorkspace), sharedWorkspace];
        let running: Id = msg_send![workspace, runningApplications];
        let mut apps = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        if !running.is_null() {
            let count: usize = msg_send![running, count];
            for index in 0..count.min(MAX_WINDOWS) {
                if std::time::Instant::now() >= deadline { break; }
                let app: Id = msg_send![running, objectAtIndex: index];
                let pid: i32 = msg_send![app, processIdentifier];
                if pid == std::process::id() as i32 { continue; }
                let name: Id = msg_send![app, localizedName];
                if name.is_null() { continue; }
                let byte_len: usize = msg_send![name, lengthOfBytesUsingEncoding: 4usize];
                if byte_len > MAX_NAME_BYTES { continue; }
                let bytes: *const std::ffi::c_char = msg_send![name, UTF8String];
                if bytes.is_null() { continue; }
                let name = std::ffi::CStr::from_ptr(bytes).to_string_lossy().into_owned();
                insert(&mut apps, name.clone(), name);
                if apps.len() == MAX_APPS { break; }
            }
        }
        let _: () = msg_send![pool, drain];
        if running.is_null() { Err(()) } else { ordered(apps) }
    }
}

#[cfg(target_os = "linux")]
fn discover() -> Catalog {
    use x11rb::{connection::Connection, protocol::xproto::{AtomEnum, ConnectionExt, MapState}};
    if std::env::var_os("WAYLAND_DISPLAY").is_some() { return Err(()); }
    let (connection, screen) = x11rb::connect(None).map_err(|_| ())?;
    let root = connection.setup().roots[screen].root;
    let atom = connection.intern_atom(false, b"_NET_CLIENT_LIST").map_err(|_| ())?.reply().map_err(|_| ())?.atom;
    let clients = connection.get_property(false, root, atom, AtomEnum::WINDOW, 0, MAX_WINDOWS as u32)
        .map_err(|_| ())?.reply().map_err(|_| ())?;
    let mut windows: Vec<u32> = clients.value32().map(|ids| ids.take(MAX_WINDOWS).collect()).unwrap_or_default();
    // A private Xvfb without a window manager has no EWMH client list. Its
    // direct root children are the actual synthetic clients, not installed apps.
    if windows.is_empty() {
        windows = connection.query_tree(root).map_err(|_| ())?.reply().map_err(|_| ())?.children;
        windows.truncate(MAX_WINDOWS);
    }
    let pid_atom = connection.intern_atom(false, b"_NET_WM_PID").map_err(|_| ())?.reply().map_err(|_| ())?.atom;
    let mut apps = Vec::new();
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    for window in windows {
        if apps.len() == MAX_APPS || std::time::Instant::now() >= deadline { break; }
        let Ok(cookie) = connection.get_window_attributes(window) else { continue; };
        let Ok(attributes) = cookie.reply() else { continue; };
        if attributes.map_state != MapState::VIEWABLE { continue; }
        if let Ok(cookie) = connection.get_property(false, window, pid_atom, AtomEnum::CARDINAL, 0, 1) {
            if let Ok(reply) = cookie.reply() {
                if reply.value32().and_then(|mut ids| ids.next()) == Some(std::process::id()) { continue; }
            }
        }
        let Ok(cookie) = connection.get_property(false, window, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256) else { continue; };
        let Ok(reply) = cookie.reply() else { continue; };
        // Exactly the class component used by linux_clipboard::SourceProbe.
        if let Some(class) = reply.value.split(|&byte| byte == 0).nth(1) {
            let source = String::from_utf8_lossy(class).into_owned();
            insert(&mut apps, source.clone(), source);
        }
    }
    ordered(apps)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn discover() -> Catalog { Err(()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalog_bounds_and_case_insensitive_deduplication() {
        let mut apps = Vec::new();
        insert(&mut apps, "Synthetic".into(), "한글 app".into());
        insert(&mut apps, "synthetic".into(), "duplicate".into());
        insert(&mut apps, "bad\nkey".into(), "bad".into());
        insert(&mut apps, "x".repeat(MAX_NAME_BYTES + 1), "oversized".into());
        assert_eq!(apps.len(), 1);
        for id in 0..MAX_APPS + 1 { insert(&mut apps, format!("app{id}"), format!("app{id}")); }
        assert_eq!(apps.len(), MAX_APPS);
    }
    #[test]
    fn worker_is_lazy_and_keeps_only_latest_pending_request() {
        let mut worker = AppCatalogWorker::new();
        assert!(worker.active.is_none());
        let (tx, rx) = mpsc::sync_channel(1);
        worker.active = Some((1, rx));
        worker.request(2);
        worker.request(3);
        assert_eq!(worker.pending, Some(3));
        assert!(worker.poll().is_none());
        // Do not run desktop discovery in this deterministic test.
        worker.pending = None;
        tx.send(Ok(Vec::new())).unwrap();
        assert_eq!(worker.poll().unwrap().0, 1);
        assert!(worker.active.is_none());
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires an isolated Windows desktop; parent serializes GUI validation"]
    fn windows_catalog_omits_own_visible_process_without_copying() {
        use windows_sys::Win32::UI::WindowsAndMessaging::*;
        // A visible synthetic window has no title or content. Discovery must
        // omit its own process identity without reading window content.
        unsafe {
            let class: Vec<u16> = "STATIC".encode_utf16().chain(Some(0)).collect();
            let hwnd = CreateWindowExW(0, class.as_ptr(), std::ptr::null(), WS_OVERLAPPEDWINDOW,
                0, 0, 80, 60, std::ptr::null_mut(), std::ptr::null_mut(),
                std::ptr::null_mut(), std::ptr::null());
            assert!(!hwnd.is_null());
            ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            let catalog = discover();
            DestroyWindow(hwnd);
            let source = super::super::win_privacy::app_name(std::env::current_exe().unwrap().to_str().unwrap()).unwrap();
            assert!(!catalog.unwrap().iter().any(|app| app.source == source));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an ephemeral CI Xvfb desktop"]
    fn x11_catalog_and_capture_use_the_same_synthetic_class() {
        use x11rb::{connection::Connection, wrapper::ConnectionExt as _,
            protocol::xproto::{AtomEnum, ConnectionExt, CreateWindowAux, PropMode, WindowClass}};
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
        assert!(std::env::var("DISPLAY").is_ok_and(|value| value != ":0" && value != ":0.0"));
        let (connection, screen) = x11rb::connect(None).unwrap();
        let window = connection.generate_id().unwrap();
        connection.create_window(0, window, connection.setup().roots[screen].root,
            0, 0, 80, 60, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new()).unwrap().check().unwrap();
        connection.change_property8(PropMode::REPLACE, window, AtomEnum::WM_CLASS,
            AtomEnum::STRING, b"synthetic\0ClipCatSyntheticCatalog\0").unwrap().check().unwrap();
        connection.map_window(window).unwrap().check().unwrap();
        let catalog = discover().unwrap();
        let capture = super::super::linux_clipboard::SourceProbe::open().unwrap().name(window).unwrap();
        assert_eq!(capture, "ClipCatSyntheticCatalog");
        assert!(catalog.iter().any(|app| app.source == capture));
        connection.destroy_window(window).unwrap().check().unwrap();
        if let Some(temp) = std::env::var_os("RUNNER_TEMP") {
            let output = std::path::PathBuf::from(temp).join("clipcat-linux-validation");
            std::fs::create_dir_all(&output).unwrap();
            std::fs::write(output.join("catalog-result.json"), serde_json::to_vec_pretty(&serde_json::json!({
                "production_catalog_verified": true,
                "capture_source_matches": true,
                "synthetic_source": "ClipCatSyntheticCatalog"
            })).unwrap()).unwrap();
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires the isolated macOS smoke fixture's known application PID"]
    #[allow(unexpected_cfgs)]
    fn mac_catalog_finds_known_fixture_application() {
        use super::super::mac_util::Id;
        use objc::{class, msg_send, sel, sel_impl};
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
        let pid: i32 = std::env::var("CLIPCAT_CATALOG_FIXTURE_PID").unwrap().parse().unwrap();
        assert!(pid > 0 && pid != std::process::id() as i32);
        // Only the known smoke-child application is queried. No window title,
        // value or foreground application's identity is observed.
        let source = unsafe {
            let pool: Id = msg_send![class!(NSAutoreleasePool), new];
            let app: Id = msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid];
            assert!(!app.is_null(), "known smoke child must be a running application");
            let name: Id = msg_send![app, localizedName];
            assert!(!name.is_null());
            let bytes: *const std::ffi::c_char = msg_send![name, UTF8String];
            assert!(!bytes.is_null());
            let source = std::ffi::CStr::from_ptr(bytes).to_string_lossy().into_owned();
            let _: () = msg_send![pool, drain];
            source
        };
        assert!(discover().unwrap().iter().any(|app| app.source == source && app.name == source));
        let output = std::path::PathBuf::from(std::env::var_os("RUNNER_TEMP").unwrap())
            .join("clipcat-macos-validation");
        std::fs::create_dir_all(&output).unwrap();
        std::fs::write(output.join("catalog-result.json"), serde_json::to_vec_pretty(&serde_json::json!({
            "production_catalog_verified": true,
            "known_fixture_pid": pid,
            "capture_source_matches": true,
            "fixture_source": source
        })).unwrap()).unwrap();
    }
}
