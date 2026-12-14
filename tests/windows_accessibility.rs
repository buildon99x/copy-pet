//! Actual UIA client against an isolated shipping app. Queries are scoped to
//! that child process's HWND; fixture text and clipboard contents are synthetic.
#![cfg(windows)]

use serde_json::json;
use std::{
    fs,
    path::PathBuf,
    process::{Child, Command},
    ptr::null_mut,
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{Interface, BSTR, VARIANT},
    Win32::{
        Foundation::HWND as UiaHwnd,
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_MULTITHREADED,
        },
        UI::Accessibility::*,
    },
};
use windows_sys::Win32::{
    Foundation::*,
    System::{DataExchange::*, Memory::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

// Exercise the production focus state machine in a child process while the
// parent owns synthetic EDIT controls, with an explicit barrier before poll.
#[cfg(not(feature = "portable"))]
#[allow(dead_code)]
#[path = "../src/platform/win_focus.rs"]
mod production_win_focus;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

unsafe fn pump() {
    let mut msg = std::mem::zeroed();
    while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}
fn wait<T>(label: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let until = Instant::now() + Duration::from_secs(12);
    loop {
        unsafe {
            pump();
        }
        if let Some(result) = probe() {
            return result;
        }
        assert!(Instant::now() < until, "timed out waiting for {label}");
        thread::sleep(Duration::from_millis(20));
    }
}

fn desktop_guard() -> Option<std::sync::MutexGuard<'static, ()>> {
    static DESKTOP: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let hosted = std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && std::env::var("RUNNER_ENVIRONMENT").as_deref() == Ok("github-hosted");
    (hosted || std::env::var("CLIPCAT_TEST_DESKTOP").as_deref() == Ok("1")).then(|| {
        let guard = DESKTOP.lock().unwrap_or_else(|error| error.into_inner());
        unsafe {
            assert!(
                !windows_sys::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
                    windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
                )
                .is_null()
            );
        }
        guard
    })
}

struct Fixture {
    child: Child,
    directory: PathBuf,
    main: HWND,
}
impl Fixture {
    fn launch() -> Self {
        Self::launch_with(
            json!([
                {"id":1,"text":"uia-alpha 한글","source":"Synthetic","ts":1,"pinned":false},
                {"id":2,"text":"uia-beta","source":"Synthetic","ts":1,"pinned":false}
            ]),
            false,
        )
    }
    fn launch_with(clips: serde_json::Value, paste_on_select: bool) -> Self {
        Self::launch_with_capture(clips, paste_on_select, false)
    }
    fn launch_with_capture(clips: serde_json::Value, paste_on_select: bool, capture: bool) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "clipcat-uia-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        fs::write(
            directory.join("state.json"),
            json!({"onboarded":true,"auto_update":false,
            "clip_capture":capture,"retention_days":0,"sound_mode":0,"lang":"en",
            "panel_autoclose":false,"paste_on_select":paste_on_select,"panel_view":0})
            .to_string(),
        )
        .unwrap();
        fs::write(
            directory.join("clips.json"),
            json!({"clips":clips}).to_string(),
        )
        .unwrap();
        let child = Command::new(env!("CARGO_BIN_EXE_clipcat"))
            .env("CLIPCAT_CONFIG_DIR", &directory)
            .spawn()
            .unwrap();
        let mut fixture = Self {
            child,
            directory,
            main: null_mut(),
        };
        fixture.main = wait("isolated UIA fixture main window", || {
            assert!(
                fixture.child.try_wait().unwrap().is_none(),
                "fixture exited before creating its UI"
            );
            unsafe { own_window(fixture.child.id(), "ClipCat") }
        });
        fixture
    }
    fn close(&mut self) {
        unsafe {
            PostMessageW(self.main, WM_CLOSE, 0, 0);
        }
        assert!(wait("UIA fixture graceful exit", || self
            .child
            .try_wait()
            .unwrap())
        .success());
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.directory);
    }
}
unsafe fn own_window(pid: u32, title: &str) -> Option<HWND> {
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let (pid, title, result) = &mut *(data as *mut (u32, &str, HWND));
        let mut candidate = 0;
        GetWindowThreadProcessId(hwnd, &mut candidate);
        if candidate == *pid && IsWindowVisible(hwnd) != 0 {
            let mut name = [0u16; 128];
            let len = GetWindowTextW(hwnd, name.as_mut_ptr(), name.len() as i32);
            if String::from_utf16_lossy(&name[..len as usize]) == *title {
                *result = hwnd;
                return 0;
            }
        }
        1
    }
    let mut data = (pid, title, null_mut() as HWND);
    EnumWindows(Some(visit), &mut data as *mut (u32, &str, HWND) as LPARAM);
    (!data.2.is_null()).then_some(data.2)
}

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}
struct Client {
    automation: IUIAutomation,
    root: IUIAutomationElement,
    pid: u32,
}
impl Client {
    unsafe fn new(hwnd: HWND, pid: u32) -> Self {
        let automation: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap();
        let root = automation.ElementFromHandle(UiaHwnd(hwnd)).unwrap();
        assert_eq!(root.CurrentProcessId().unwrap(), pid as i32);
        Self {
            automation,
            root,
            pid,
        }
    }
    unsafe fn find_in(
        &self,
        parent: &IUIAutomationElement,
        name: &str,
    ) -> Option<IUIAutomationElement> {
        let condition = self
            .automation
            .CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(name))
            .unwrap();
        parent.FindFirst(TreeScope_Descendants, &condition).ok()
    }
    unsafe fn named(&self, name: &str) -> IUIAutomationElement {
        wait(name, || self.find_in(&self.root, name))
    }
    unsafe fn typed(&self, name: &str, role: UIA_CONTROLTYPE_ID) -> IUIAutomationElement {
        let diagnostic = format!("UIA control {name:?} with role {}", role.0);
        let name = self
            .automation
            .CreatePropertyCondition(UIA_NamePropertyId, &VARIANT::from(name))
            .unwrap();
        let role = self
            .automation
            .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(role.0))
            .unwrap();
        let condition = self.automation.CreateAndCondition(&name, &role).unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| wait(&diagnostic, || {
            self.root.FindFirst(TreeScope_Descendants, &condition).ok()
        })));
        match result { Ok(element) => element, Err(error) => { self.snapshot("missing-control"); std::panic::resume_unwind(error) } }
    }
    unsafe fn child_named(
        &self,
        parent: &IUIAutomationElement,
        name: &str,
    ) -> IUIAutomationElement {
        wait(name, || self.find_in(parent, name))
    }
    unsafe fn all(&self) -> Vec<IUIAutomationElement> {
        let elements = self
            .root
            .FindAll(
                TreeScope_Descendants,
                &self.automation.CreateTrueCondition().unwrap(),
            )
            .unwrap();
        (0..elements.Length().unwrap())
            .map(|index| {
                let element = elements.GetElement(index).unwrap();
                assert_eq!(
                    element.CurrentProcessId().unwrap(),
                    self.pid as i32,
                    "UIA traversal escaped the fixture window"
                );
                element
            })
            .collect()
    }
    unsafe fn snapshot(&self, stage: &str) {
        if let Some(directory) = std::env::var_os("CLIPCAT_ACCESSIBILITY_EVIDENCE") {
            fs::create_dir_all(&directory).unwrap();
            let nodes = self.all().into_iter().map(|node| json!({
                "name":node.CurrentName().unwrap().to_string(),
                "control_type":node.CurrentControlType().unwrap().0,
                "selected":node.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
                    .ok().and_then(|pattern|pattern.CurrentIsSelected().ok()).map(|value|value.as_bool()),
                "value":node.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok().and_then(|pattern|pattern.CurrentValue().ok()).map(|value|value.to_string())
            })).collect::<Vec<_>>();
            let backend = if cfg!(feature = "portable") {
                "portable"
            } else {
                "native"
            };
            fs::write(
                PathBuf::from(directory).join(format!("uia-{backend}-{stage}.json")),
                json!({"nodes":nodes}).to_string(),
            )
            .unwrap();
        }
    }

    unsafe fn editor_failure(&self, hwnd: HWND, editor: &IUIAutomationElement, stage: &str) {
        let current = editor.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .and_then(|pattern| pattern.CurrentValue()).map(|value| value.to_string());
        let selection = editor.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .and_then(|pattern| pattern.GetSelection()).and_then(|ranges| {
                (0..ranges.Length()?).map(|index| ranges.GetElement(index)?.GetText(-1).map(|value| value.to_string()))
                    .collect::<windows::core::Result<Vec<_>>>()
            });
        let focus = editor.CurrentHasKeyboardFocus().map(|value| value.as_bool());
        eprintln!("{stage}: current_value={current:?}, selected_text={selection:?}, editor_focus={focus:?}, fixture_foreground={}", GetForegroundWindow() == hwnd);
        self.snapshot(stage);
        if let Some(directory) = std::env::var_os("CLIPCAT_ACCESSIBILITY_EVIDENCE") {
            let directory = PathBuf::from(directory);
            let backend = if cfg!(feature = "portable") { "portable" } else { "native" };
            fs::create_dir_all(&directory).unwrap();
            fs::write(directory.join(format!("uia-{backend}-{stage}-editor.json")), json!({
                "current_value": current.map_err(|error| error.to_string()),
                "selected_text": selection.map_err(|error| error.to_string()),
                "editor_focus": focus.map_err(|error| error.to_string()),
                "fixture_foreground": GetForegroundWindow() == hwnd
            }).to_string()).unwrap();
            if let Err(error) = save_owned_window(hwnd, self.pid, &directory.join(format!("uia-{backend}-{stage}.png"))) {
                eprintln!("could not print owned fixture diagnostic: {error}");
            }
        }
    }
}

/// Print only this known fixture process's window into private memory. No
/// desktop or unrelated application's pixels are read for failure diagnostics.
unsafe fn save_owned_window(hwnd: HWND, pid: u32, destination: &std::path::Path) -> Result<(), String> {
    use windows_sys::Win32::Graphics::Gdi::*;
    #[link(name = "user32")]
    extern "system" { fn PrintWindow(window: HWND, dc: HDC, flags: u32) -> BOOL; }
    let mut actual = 0;
    GetWindowThreadProcessId(hwnd, &mut actual);
    if actual != pid { return Err("diagnostic window no longer belongs to the fixture".into()); }
    let mut rect: RECT = std::mem::zeroed();
    if GetWindowRect(hwnd, &mut rect) == 0 { return Err("GetWindowRect failed".into()); }
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    if width <= 0 || height <= 0 || i64::from(width) * i64::from(height) > 16 * 1024 * 1024 { return Err("invalid diagnostic dimensions".into()); }
    let mut pixels = tiny_skia::Pixmap::new(width as u32, height as u32).ok_or("diagnostic pixmap allocation failed")?;
    let dc = CreateCompatibleDC(null_mut());
    if dc.is_null() { return Err("diagnostic DC allocation failed".into()); }
    let mut info: BITMAPINFO = std::mem::zeroed();
    info.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = width;
    info.bmiHeader.biHeight = -height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let mut bits = null_mut();
    let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if bitmap.is_null() || bits.is_null() { if !bitmap.is_null() { DeleteObject(bitmap); } DeleteDC(dc); return Err("diagnostic DIB allocation failed".into()); }
    let previous = SelectObject(dc, bitmap);
    let printed = PrintWindow(hwnd, dc, PW_RENDERFULLCONTENT);
    GdiFlush();
    let bytes = std::slice::from_raw_parts(bits.cast::<u8>(), pixels.data().len());
    for (pixel, source) in pixels.data_mut().as_chunks_mut::<4>().0.iter_mut().zip(bytes.as_chunks::<4>().0) {
        pixel.copy_from_slice(&[source[2], source[1], source[0], 255]);
    }
    SelectObject(dc, previous); DeleteObject(bitmap); DeleteDC(dc);
    if printed == 0 { return Err("PrintWindow failed".into()); }
    pixels.save_png(destination).map_err(|error| error.to_string())
}
unsafe fn invoke(element: &IUIAutomationElement) {
    element
        .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
        .unwrap()
        .Invoke()
        .unwrap();
}
unsafe fn value(element: &IUIAutomationElement, text: &str) {
    element
        .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
        .unwrap()
        .SetValue(&BSTR::from(text))
        .unwrap();
}
unsafe fn selected(element: &IUIAutomationElement) -> bool {
    element
        .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
        .unwrap()
        .CurrentIsSelected()
        .unwrap()
        .as_bool()
}
unsafe fn description(element: &IUIAutomationElement) -> String {
    element
        .cast::<IUIAutomationElement6>()
        .unwrap()
        .CurrentFullDescription()
        .unwrap()
        .to_string()
}
unsafe fn keyboard(hwnd: HWND, key: u16, scan: u32) {
    assert_ne!(
        PostMessageW(hwnd, WM_KEYDOWN, key as usize, ((scan << 16) | 1) as isize),
        0
    );
    assert_ne!(
        PostMessageW(
            hwnd,
            WM_KEYUP,
            key as usize,
            ((scan << 16) | 0xc0000001) as isize
        ),
        0
    );
}

unsafe fn delete_key(hwnd: HWND) {
    #[cfg(not(feature = "portable"))]
    {
        assert_ne!(PostMessageW(hwnd, WM_KEYDOWN, VK_DELETE as usize, ((0x53u32 << 16) | (1 << 24) | 1) as isize), 0);
        assert_ne!(PostMessageW(hwnd, WM_KEYUP, VK_DELETE as usize, ((0x53u32 << 16) | (1 << 24) | 0xc0000001) as isize), 0);
    }
    #[cfg(feature = "portable")]
    {
        assert_eq!(GetForegroundWindow(), hwnd, "Delete must target only the synthetic fixture");
        let mut keys: [INPUT; 2] = std::mem::zeroed();
        for (input, flags) in keys.iter_mut().zip([KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY,
            KEYEVENTF_SCANCODE | KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP]) {
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wScan = 0x53;
            input.Anonymous.ki.dwFlags = flags;
        }
        assert_eq!(SendInput(2, keys.as_ptr(), std::mem::size_of::<INPUT>() as i32), 2);
    }
}
unsafe fn click_element(hwnd: HWND, element: &IUIAutomationElement) {
    pointer_click_element(hwnd, element);
    element.SetFocus().unwrap();
}

/// Physical input only: SetFocus would enable semantic navigation and conceal
/// regressions in ordinary search editing before Ctrl+F6 is ever pressed.
unsafe fn pointer_click_element(hwnd: HWND, element: &IUIAutomationElement) {
    let rect = element.CurrentBoundingRectangle().unwrap();
    let point = POINT {
        x: (rect.left + rect.right) / 2,
        y: (rect.top + rect.bottom) / 2,
    };
    assert_eq!(
        WindowFromPoint(point),
        hwnd,
        "fixture control must be unobstructed before clicking"
    );
    assert_ne!(SetCursorPos(point.x, point.y), 0);
    let mut clicks: [INPUT; 2] = std::mem::zeroed();
    for (input, flags) in clicks
        .iter_mut()
        .zip([MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP])
    {
        input.r#type = INPUT_MOUSE;
        input.Anonymous.mi.dwFlags = flags;
    }
    assert_eq!(
        SendInput(2, clicks.as_ptr(), std::mem::size_of::<INPUT>() as i32),
        2
    );
    wait("fixture window activation", || {
        (GetForegroundWindow() == hwnd).then_some(())
    });
}

/// Ordinary mouse entry must not enable semantic keyboard mode as an AT Focus
/// request would. Hover only an opaque pixel of our synthetic companion.
unsafe fn hover_companion(hwnd: HWND, client: &Client) {
    let rect = client.named("Pet the cat").CurrentBoundingRectangle().unwrap();
    let point = (rect.top..rect.bottom).step_by(3).find_map(|y| {
        (rect.left..rect.right).step_by(3).map(|x| POINT { x, y })
            .find(|point| WindowFromPoint(*point) == hwnd)
    }).expect("synthetic cat must have an unobstructed opaque hover point");
    assert_ne!(SetCursorPos(point.x, point.y), 0);
    client.typed("Clipboard", UIA_ButtonControlTypeId);
}

/// Keep the AT focus on the previous row until the actual pointer handler
/// changes it. Calling element.SetFocus here would hide the pointer regression.
unsafe fn pointer_click_and_type_z(hwnd: HWND, element: &IUIAutomationElement) {
    let rect = element.CurrentBoundingRectangle().unwrap();
    let point = POINT {
        x: (rect.left + rect.right) / 2,
        y: (rect.top + rect.bottom) / 2,
    };
    #[cfg(not(feature = "portable"))]
    {
        let mut point = point;
        assert_ne!(
            windows_sys::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut point),
            0
        );
        let mut client: RECT = std::mem::zeroed();
        assert_ne!(GetClientRect(hwnd, &mut client), 0);
        assert!(point.x >= 0 && point.y >= 0 && point.x < client.right && point.y < client.bottom);
        let position = ((point.y as u16 as u32) << 16 | point.x as u16 as u32) as isize;
        assert_ne!(PostMessageW(hwnd, WM_LBUTTONDOWN, 1, position), 0);
        assert_ne!(PostMessageW(hwnd, WM_LBUTTONUP, 0, position), 0);
        assert_ne!(PostMessageW(hwnd, WM_CHAR, b'z' as usize, 0), 0);
    }
    #[cfg(feature = "portable")]
    {
        assert_eq!(WindowFromPoint(point), hwnd, "synthetic search must be unobstructed before pointer input");
        assert_ne!(SetCursorPos(point.x, point.y), 0);
        let mut inputs: [INPUT; 4] = std::mem::zeroed();
        for (input, flags) in inputs[..2].iter_mut().zip([MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP]) {
            input.r#type = INPUT_MOUSE;
            input.Anonymous.mi.dwFlags = flags;
        }
        for (input, flags) in inputs[2..].iter_mut().zip([KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP]) {
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wScan = b'z' as u16;
            input.Anonymous.ki.dwFlags = flags;
        }
        assert_eq!(SendInput(4, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32), 4);
    }
}
unsafe fn ctrl_v() {
    ctrl_key(b'V' as u16);
}
unsafe fn ctrl_key(key: u16) {
    let mut keys: [INPUT; 4] = std::mem::zeroed();
    for (input, (key, flags)) in keys.iter_mut().zip([
        (VK_CONTROL, 0),
        (key, 0),
        (key, KEYEVENTF_KEYUP),
        (VK_CONTROL, KEYEVENTF_KEYUP),
    ]) {
        input.r#type = INPUT_KEYBOARD;
        input.Anonymous.ki.wVk = key;
        input.Anonymous.ki.dwFlags = flags;
    }
    assert_eq!(
        SendInput(4, keys.as_ptr(), std::mem::size_of::<INPUT>() as i32),
        4
    );
}

struct ClipboardOwner(HWND);
impl ClipboardOwner {
    unsafe fn new() -> Self {
        let hwnd = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            null_mut(),
            null_mut(),
            std::ptr::null(),
        );
        assert!(!hwnd.is_null());
        Self(hwnd)
    }
    unsafe fn write(&self, text: &str) -> u32 {
        let bytes = wide(text);
        let data = GlobalAlloc(GMEM_MOVEABLE, bytes.len() * 2);
        assert!(!data.is_null());
        let ptr = GlobalLock(data);
        assert!(!ptr.is_null());
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
        GlobalUnlock(data);
        wait("synthetic clipboard lock", || {
            (OpenClipboard(self.0) != 0).then_some(())
        });
        assert_ne!(EmptyClipboard(), 0);
        assert!(!SetClipboardData(13, data).is_null());
        assert_ne!(CloseClipboard(), 0);
        GetClipboardSequenceNumber()
    }
}
impl Drop for ClipboardOwner {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
unsafe fn clipboard_matches(owner: HWND, text: &str) -> bool {
    if GetClipboardOwner() != owner || OpenClipboard(null_mut()) == 0 {
        return false;
    }
    let data = GetClipboardData(13);
    let bytes = wide(text);
    let same = if data.is_null() || GlobalSize(data) < bytes.len() * 2 {
        false
    } else {
        let ptr = GlobalLock(data);
        let same =
            !ptr.is_null() && std::slice::from_raw_parts(ptr.cast::<u16>(), bytes.len()) == bytes;
        if !ptr.is_null() {
            GlobalUnlock(data);
        }
        same
    };
    CloseClipboard();
    same
}

#[cfg(not(feature = "portable"))]
#[test]
fn app_manager_blocks_hidden_history_ocr_commands_and_preview() {
    let Some(_desktop) = desktop_guard() else { return; };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        let image = clipcat::clip_image::ClipImage::from_pixmap(&tiny_skia::Pixmap::new(2, 2).unwrap()).unwrap();
        let mut fixture = Fixture::launch_with(json!([{
            "id":1,"text":"","source":"Synthetic","ts":1,"pinned":true,
            "image":image,"ocr_text":"synthetic hidden OCR must not be copied"
        }]), false);
        let client = Client::new(fixture.main, fixture.child.id());
        client.typed("Pet the cat", UIA_ButtonControlTypeId).SetFocus().unwrap();
        invoke(&client.typed("Clipboard", UIA_ButtonControlTypeId));
        invoke(&client.typed("App copy capture", UIA_ButtonControlTypeId));
        client.typed("Search apps", UIA_EditControlTypeId);
        let owner = ClipboardOwner::new();
        let sentinel = owner.write("synthetic manager OCR output sentinel");
        keyboard(fixture.main, VK_F8, 0x42);
        keyboard(fixture.main, VK_F9, 0x43);
        keyboard(fixture.main, VK_F10, 0x44);
        thread::sleep(Duration::from_millis(160));
        assert_eq!(GetClipboardSequenceNumber(), sentinel, "manager leaked cached hidden-history OCR text");
        let popup = GetWindow(fixture.main, GW_ENABLEDPOPUP);
        assert!(popup.is_null() || popup == fixture.main, "manager opened hidden-history OCR preview");
        client.typed("Search apps", UIA_EditControlTypeId);
        client.snapshot("app-manager-ocr-modal-guard");
        fixture.close();
    }
}

#[cfg(not(feature = "portable"))]
#[test]
fn pointer_hover_crosses_transparent_gap_to_icons_and_clears_on_exit() {
    let Some(_desktop) = desktop_guard() else { return; };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        let mut fixture = Fixture::launch();
        let client = Client::new(fixture.main, fixture.child.id());
        let mut window: RECT = std::mem::zeroed();
        assert_ne!(GetWindowRect(fixture.main, &mut window), 0);
        let outside = POINT {
            x: if window.left > GetSystemMetrics(SM_CXSCREEN) / 2 { 0 } else { GetSystemMetrics(SM_CXSCREEN) - 1 },
            y: if window.top > GetSystemMetrics(SM_CYSCREEN) / 2 { 0 } else { GetSystemMetrics(SM_CYSCREEN) - 1 },
        };
        SetCursorPos(outside.x, outside.y);
        let cat = client.named("Pet the cat");
        wait("hover icons initially hidden", || client.find_in(&client.root, "Choose cat").is_none().then_some(()));
        let rect = cat.CurrentBoundingRectangle().unwrap();
        let opaque = (rect.top..rect.bottom).step_by(3).find_map(|y| {
            (rect.left..rect.right).step_by(3).map(|x| POINT { x, y })
                .find(|point| WindowFromPoint(*point) == fixture.main)
        }).expect("synthetic cat must have an unobstructed opaque hover point");
        SetCursorPos(opaque.x, opaque.y);
        let icon = client.typed("Choose cat", UIA_ButtonControlTypeId);
        let icon_bounds = icon.CurrentBoundingRectangle().unwrap();
        let gap = POINT { x: (icon_bounds.left + icon_bounds.right) / 2, y: icon_bounds.bottom + 8 };
        assert!(gap.x >= window.left && gap.x < window.right && gap.y >= window.top && gap.y < window.bottom);
        assert_ne!(WindowFromPoint(gap), fixture.main, "the alpha gap must remain click-through");
        SetCursorPos(gap.x, gap.y);
        // Deliberately dwell beyond multiple UI ticks: the icon must remain
        // reachable while the pointer traverses the transparent cat/icon gap.
        thread::sleep(Duration::from_millis(160));
        assert!(client.find_in(&client.root, "Choose cat").is_some(), "transparent gap retired an active local hover");
        client.snapshot("companion-hover-alpha-gap");
        pointer_click_element(fixture.main, &icon);
        // Focusing a gallery control must not arm closed-companion keyboard
        // visibility that would outlive the actual pointer hover.
        client.typed("Birman", UIA_RadioButtonControlTypeId).SetFocus().unwrap();
        invoke(&client.named("Close"));
        SetCursorPos(outside.x, outside.y);
        wait("rectangle exit hides hover controls", || {
            (client.find_in(&client.root, "Choose cat").is_none()
                && client.find_in(&client.root, "Clipboard").is_none()).then_some(())
        });
        client.snapshot("companion-hover-exit");
        fixture.close();
    }
}

#[test]
fn app_manager_escape_returns_or_closes_after_one_press_with_assistive_focus() {
    let Some(_desktop) = desktop_guard() else { return; };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        let mut fixture = Fixture::launch_with(json!([]), false);
        let client = Client::new(fixture.main, fixture.child.id());
        client.typed("Pet the cat", UIA_ButtonControlTypeId).SetFocus().unwrap();
        invoke(&client.typed("Clipboard", UIA_ButtonControlTypeId));
        invoke(&client.typed("App copy capture", UIA_ButtonControlTypeId));
        let search = client.typed("Search apps", UIA_EditControlTypeId);
        search.SetFocus().unwrap();
        value(&search, "synthetic manager query");
        keyboard(fixture.main, VK_ESCAPE, 0x01);
        client.typed("Search clipboard history", UIA_EditControlTypeId);
        assert!(client.find_in(&client.root, "Search apps").is_none());

        invoke(&client.typed("App copy capture", UIA_ButtonControlTypeId));
        invoke(&client.typed("Add app", UIA_ButtonControlTypeId));
        client.typed("Back", UIA_ButtonControlTypeId);
        let search = client.typed("Search apps", UIA_EditControlTypeId);
        search.SetFocus().unwrap();
        value(&search, "synthetic picker query");
        keyboard(fixture.main, VK_ESCAPE, 0x01);
        client.typed("Add app", UIA_ButtonControlTypeId);
        assert!(client.find_in(&client.root, "Back").is_none());
        let search = client.typed("Search apps", UIA_EditControlTypeId);
        search.SetFocus().unwrap();
        keyboard(fixture.main, VK_ESCAPE, 0x01);
        client.typed("Search clipboard history", UIA_EditControlTypeId);
        fixture.close();
        let state: serde_json::Value = serde_json::from_slice(&fs::read(fixture.directory.join("state.json")).unwrap()).unwrap();
        assert!(state["excluded_sources"].as_array().unwrap().is_empty());
    }
}

#[test]
fn empty_history_discovers_running_app_and_changes_only_future_capture_with_undo() {
    let Some(_desktop) = desktop_guard() else { return; };
    unsafe {
        use clipcat::i18n::{app_manager, source_capture_action, AppManagerText as M, Lang};
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        // This known visible window belongs to the test process, not ClipCat.
        // It has no title/text. Its executable identity is discoverable before
        // the first synthetic clipboard write from this process.
        let external = CreateWindowExW(0, wide("STATIC").as_ptr(), std::ptr::null(), WS_OVERLAPPEDWINDOW,
            0, 0, 80, 60, null_mut(), null_mut(), null_mut(), std::ptr::null());
        assert!(!external.is_null());
        struct Visible(HWND);
        impl Drop for Visible { fn drop(&mut self) { unsafe { DestroyWindow(self.0); } } }
        let _external = Visible(external);
        ShowWindow(external, SW_SHOWNOACTIVATE);
        let source = std::env::current_exe().unwrap().file_stem().unwrap().to_string_lossy().into_owned();
        let mut fixture = Fixture::launch_with_capture(json!([]), false, true);
        let client = Client::new(fixture.main, fixture.child.id());
        client.typed("Pet the cat", UIA_ButtonControlTypeId).SetFocus().unwrap();
        invoke(&client.typed("Clipboard", UIA_ButtonControlTypeId));
        invoke(&client.typed(app_manager(Lang::En, M::Title), UIA_ButtonControlTypeId));
        client.typed(app_manager(Lang::En, M::Search), UIA_EditControlTypeId);
        assert!(client.find_in(&client.root, "uia-alpha 한글").is_none());
        invoke(&client.typed(app_manager(Lang::En, M::Add), UIA_ButtonControlTypeId));
        // Picker and manager have distinct editor identities. Wait for the
        // visible transition before acquiring the new search provider.
        client.typed(app_manager(Lang::En, M::Back), UIA_ButtonControlTypeId);
        let search = client.typed(app_manager(Lang::En, M::Search), UIA_EditControlTypeId);
        value(&search, &source);
        client.typed(&source, UIA_ListItemControlTypeId);
        // Keep the same Enter press held across Picker -> Manage. Repeats
        // belong to the original Add gesture and must never enable capture.
        assert_ne!(PostMessageW(fixture.main, WM_KEYDOWN, VK_RETURN as usize, (0x1c << 16) | 1), 0);
        wait("picker retires after explicit add", || client.find_in(&client.root, app_manager(Lang::En, M::Back)).is_none().then_some(()));
        for _ in 0..3 {
            assert_ne!(PostMessageW(fixture.main, WM_KEYDOWN, VK_RETURN as usize, (0x1c << 16) | (1 << 30) | 1), 0);
        }
        assert_ne!(PostMessageW(fixture.main, WM_KEYUP, VK_RETURN as usize, ((0x1c_u32 << 16) | 0xc0000001) as isize), 0);
        thread::sleep(Duration::from_millis(120));
        let row = client.typed(&source, UIA_ListItemControlTypeId);
        wait("newly added app starts excluded", || description(&row).contains(app_manager(Lang::En, M::DontCollect)).then_some(()));
        client.snapshot("app-manager-added-without-copy");
        let owner = ClipboardOwner::new();
        owner.write("synthetic excluded before first copy");
        assert_ne!(PostMessageW(fixture.main, WM_KEYDOWN, VK_RETURN as usize, (0x1c << 16) | 1), 0);
        let row = client.typed(&source, UIA_ListItemControlTypeId);
        wait("explicit capture enabled", || description(&row).contains(app_manager(Lang::En, M::Collect)).then_some(()));
        for _ in 0..3 {
            assert_ne!(PostMessageW(fixture.main, WM_KEYDOWN, VK_RETURN as usize, (0x1c << 16) | (1 << 30) | 1), 0);
        }
        assert_ne!(PostMessageW(fixture.main, WM_KEYUP, VK_RETURN as usize, ((0x1c_u32 << 16) | 0xc0000001) as isize), 0);
        thread::sleep(Duration::from_millis(120));
        assert!(description(&row).contains(app_manager(Lang::En, M::Collect)), "held Enter toggled the managed capture policy again");
        owner.write("synthetic allowed first copy");
        // Autosave is intentionally 30 seconds. Observe the live history here,
        // then verify durable contents after a normal close instead of treating
        // the initial on-disk fixture as the live store.
        invoke(&client.typed(app_manager(Lang::En, M::Close), UIA_ButtonControlTypeId));
        client.typed("synthetic allowed first copy", UIA_ListItemControlTypeId);
        assert!(client.find_in(&client.root, "synthetic excluded before first copy").is_none());
        invoke(&client.typed(app_manager(Lang::En, M::Title), UIA_ButtonControlTypeId));
        let row = client.typed(&source, UIA_ListItemControlTypeId);
        invoke(&client.child_named(&row, source_capture_action(Lang::En, false)));
        let row = client.typed(&source, UIA_ListItemControlTypeId);
        wait("capture off leaves existing history", || description(&row).contains(app_manager(Lang::En, M::DontCollect)).then_some(()));
        owner.write("synthetic excluded after history exists");
        invoke(&client.typed(app_manager(Lang::En, M::Undo), UIA_ButtonControlTypeId));
        let row = client.typed(&source, UIA_ListItemControlTypeId);
        wait("undo restores capture", || description(&row).contains(app_manager(Lang::En, M::Collect)).then_some(()));
        owner.write("synthetic allowed after undo");
        client.snapshot("app-manager-undo");
        invoke(&client.typed(app_manager(Lang::En, M::Close), UIA_ButtonControlTypeId));
        client.typed("synthetic allowed after undo", UIA_ListItemControlTypeId);
        client.typed("synthetic allowed first copy", UIA_ListItemControlTypeId);
        assert!(client.find_in(&client.root, "synthetic excluded after history exists").is_none());
        fixture.close();
        let data: serde_json::Value = serde_json::from_slice(&fs::read(fixture.directory.join("clips.json")).unwrap()).unwrap();
        let saved: Vec<_> = data["clips"].as_array().unwrap().iter().map(|clip| clip["text"].as_str().unwrap()).collect();
        assert_eq!(saved, ["synthetic allowed after undo", "synthetic allowed first copy"]);
    }
}

#[test]
fn shipping_uia_provider_exposes_and_operates_gallery_history_search_and_tags() {
    let Some(_desktop) = desktop_guard() else {
        return;
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        let mut fixture = Fixture::launch();
        let client = Client::new(fixture.main, fixture.child.id());
        // These former feature chords must be available while ClipCat runs.
        let lease = CreateWindowExW(0, wide("STATIC").as_ptr(), std::ptr::null(), 0,
            0, 0, 0, 0, HWND_MESSAGE, null_mut(), null_mut(), std::ptr::null());
        assert!(!lease.is_null());
        for (id, key) in [(91, b'J'), (92, b'K'), (93, b'L')] {
            assert_ne!(RegisterHotKey(lease, id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key.into()), 0,
                "former chord Ctrl+Alt+{} remains claimed", char::from(key));
            UnregisterHotKey(lease, id);
        }
        DestroyWindow(lease);
        let owner = ClipboardOwner::new();
        let sentinel = owner.write("synthetic UIA selection sentinel");
        let mut bounds: RECT = std::mem::zeroed();
        assert_ne!(GetWindowRect(fixture.main, &mut bounds), 0);
        SetCursorPos(bounds.right + 20, bounds.bottom + 20);
        client.named("Pet the cat");
        wait("idle companion icons hidden", || {
            (client.find_in(&client.root, "Choose cat").is_none()
                && client.find_in(&client.root, "Clipboard").is_none()).then_some(())
        });
        client.snapshot("companion-idle-hidden-controls");
        client.typed("Pet the cat", UIA_ButtonControlTypeId).SetFocus().unwrap();
        let choose = client.typed("Choose cat", UIA_ButtonControlTypeId);
        assert_eq!(
            choose.CurrentControlType().unwrap(),
            UIA_ButtonControlTypeId
        );
        client.snapshot("companion");
        invoke(&choose);
        let birman = client.typed("Birman", UIA_RadioButtonControlTypeId);
        assert_eq!(
            birman.CurrentControlType().unwrap(),
            UIA_RadioButtonControlTypeId
        );
        birman
            .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            .unwrap()
            .Select()
            .unwrap();
        wait("selected Birman radio", || {
            selected(&client.named("Birman")).then_some(())
        });
        let radios = client
            .all()
            .iter()
            .filter(|node| node.CurrentControlType().unwrap() == UIA_RadioButtonControlTypeId)
            .count();
        assert_eq!(
            radios, 16,
            "all twelve cats and four preview modes must be exposed"
        );
        client.snapshot("gallery");
        invoke(&client.named("Choose this cat"));
        invoke(&client.typed("Clipboard", UIA_ButtonControlTypeId));
        let alpha = client.named("uia-alpha 한글");
        let beta = client.named("uia-beta");
        assert_eq!(
            alpha.CurrentControlType().unwrap(),
            UIA_ListItemControlTypeId
        );
        beta.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId)
            .unwrap()
            .Select()
            .unwrap();
        wait("UIA row selection", || {
            selected(&client.named("uia-beta")).then_some(())
        });
        assert_eq!(
            GetClipboardSequenceNumber(),
            sentinel,
            "selecting a history row must not copy or paste it"
        );
        alpha.SetFocus().unwrap();
        wait("row focus selects alpha", || {
            selected(&client.named("uia-alpha 한글")).then_some(())
        });
        assert_eq!(
            GetClipboardSequenceNumber(),
            sentinel,
            "focusing a history row must not copy or paste it"
        );
        let old_copy = client.child_named(&alpha, "Copy clip");
        invoke(&old_copy);
        wait("explicit accessible copy", || {
            clipboard_matches(fixture.main, "uia-alpha 한글").then_some(())
        });
        let search = client.named("Search clipboard history");
        assert_eq!(search.CurrentControlType().unwrap(), UIA_EditControlTypeId);
        search.SetFocus().unwrap();
        value(&search, "uia-beta");
        wait("search filters alpha", || {
            client
                .find_in(&client.root, "uia-alpha 한글")
                .is_none()
                .then_some(())
        });
        let text = search
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .unwrap();
        wait("accessible search value", || {
            (text.DocumentRange().ok()?.GetText(-1).ok()? == "uia-beta").then_some(())
        });
        text.DocumentRange().unwrap().Select().unwrap();
        wait("search text selection", || {
            let ranges = text.GetSelection().ok()?;
            (ranges.Length().ok()? == 1
                && ranges.GetElement(0).ok()?.GetText(-1).ok()? == "uia-beta")
                .then_some(())
        });
        let stale_sequence = owner.write("synthetic UIA stale node sentinel");
        let _ = old_copy
            .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
            .and_then(|pattern| pattern.Invoke());
        for _ in 0..10 {
            pump();
            thread::sleep(Duration::from_millis(20));
            assert_eq!(
                GetClipboardSequenceNumber(),
                stale_sequence,
                "filtered stale node performed output"
            );
        }
        value(&search, "");
        let alpha = client.named("uia-alpha 한글");
        invoke(&client.child_named(&alpha, "More actions"));
        invoke(&client.child_named(&alpha, "Edit tags"));
        let tags = client.typed("Edit tags", UIA_EditControlTypeId);
        assert_eq!(tags.CurrentControlType().unwrap(), UIA_EditControlTypeId);
        tags.SetFocus().unwrap();
        value(&tags, "work, 한글");
        wait("tag edit value", || {
            tags.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                .ok()?
                .CurrentValue()
                .ok()?
                .to_string()
                .eq("work, 한글")
                .then_some(())
        });
        keyboard(fixture.main, VK_RETURN, 0x1c);
        wait("tag editor commits", || {
            client
                .find_in(&client.root, "Search clipboard history")
                .is_some()
                .then_some(())
        });
        wait("tags exposed in row description", || {
            description(&client.named("uia-alpha 한글"))
                .contains("한글")
                .then_some(())
        });
        client.snapshot("history");
        // Retired feature entry points must be absent in both localized trees.
        for name in ["Queue F2", "Add/remove F3", "Change shortcut", "대기열 F2", "추가/제거 F3"] {
            assert!(client.find_in(&client.root, name).is_none(), "removed control: {name}");
        }
        let search = client.named("Search clipboard history");
        search.SetFocus().unwrap();
        value(&search, "uia-");
        wait("exact history query before retired keys", || {
            (search.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).ok()?.CurrentValue().ok()?.to_string() == "uia-").then_some(())
        });
        for (vk, scan) in [(VK_F2, 0x3c), (VK_F3, 0x3d), (VK_F4, 0x3e), (VK_F5, 0x3f), (VK_F6, 0x40), (VK_F7, 0x41)] {
            keyboard(fixture.main, vk, scan);
            assert_eq!(search.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).unwrap().CurrentValue().unwrap().to_string(), "uia-");
            client.named("uia-alpha 한글");
            client.named("uia-beta");
        }
        value(&search, "");
        invoke(&client.named("Language"));
        client.named("클립보드 기록 검색");
        for node in client.all() {
            let name = node.CurrentName().unwrap().to_string();
            assert!(!name.contains("F2") && !name.contains("F3") && !name.contains("대기열") && !name.contains("Queue"), "removed Korean control: {name}");
        }
        invoke(&client.named("언어"));
        client.named("Search clipboard history");
        invoke(&client.named("Close"));
        client.typed("Pet the cat", UIA_ButtonControlTypeId).SetFocus().unwrap();
        client.typed("Clipboard", UIA_ButtonControlTypeId);
        #[cfg(not(feature = "portable"))]
        native_flyout_paste(&mut fixture);
        fixture.close();
        let state: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture.directory.join("state.json")).unwrap())
                .unwrap();
        assert_eq!(state["cat_kind"], "birman");
        let clips: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture.directory.join("clips.json")).unwrap())
                .unwrap();
        assert!(clips["clips"]
            .as_array()
            .unwrap()
            .iter()
            .find(|clip| clip["id"] == 1)
            .unwrap()["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tag| tag == "한글"));
    }
}

#[test]
fn focused_editor_selection_delete_paste_and_held_clear_confirmation_follow_keyboard_contracts() {
    let Some(_desktop) = desktop_guard() else {
        return;
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        let mut fixture = Fixture::launch();
        let client = Client::new(fixture.main, fixture.child.id());
        let owner = ClipboardOwner::new();
        hover_companion(fixture.main, &client);
        pointer_click_element(fixture.main, &client.typed("Clipboard", UIA_ButtonControlTypeId));
        let search = client.named("Search clipboard history");
        pointer_click_and_type_z(fixture.main, &search);
        let ordinary_value = search.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).unwrap();
        wait("ordinary pointer search before control navigation", || {
            (ordinary_value.CurrentValue().ok()? == "z").then_some(())
        });
        assert_eq!(GetForegroundWindow(), fixture.main);
        ctrl_key(b'A' as u16);
        let ordinary_text = search.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).unwrap();
        wait("ordinary Ctrl+A selects the complete search", || {
            let selection = ordinary_text.GetSelection().ok()?;
            (selection.Length().ok()? == 1 && selection.GetElement(0).ok()?.GetText(-1).ok()? == "z").then_some(())
        });
        owner.write("NEW한글 🐱");
        ctrl_v();
        wait("ordinary selection paste replaces the query", || {
            (ordinary_value.CurrentValue().ok()? == "NEW한글 🐱").then_some(())
        });
        ctrl_key(b'A' as u16);
        wait("ordinary Unicode query selects completely", || {
            let selection = ordinary_text.GetSelection().ok()?;
            (selection.Length().ok()? == 1 && selection.GetElement(0).ok()?.GetText(-1).ok()? == "NEW한글 🐱").then_some(())
        });
        let mut backspace: [INPUT; 2] = std::mem::zeroed();
        for (input, flags) in backspace.iter_mut().zip([0, KEYEVENTF_KEYUP]) {
            input.r#type = INPUT_KEYBOARD;
            input.Anonymous.ki.wVk = VK_BACK;
            input.Anonymous.ki.dwFlags = flags;
        }
        assert_eq!(SendInput(2, backspace.as_ptr(), std::mem::size_of::<INPUT>() as i32), 2);
        wait("ordinary Backspace clears only the selected query", || {
            ordinary_value.CurrentValue().ok()?.to_string().is_empty().then_some(())
        });
        client.named("uia-alpha 한글");
        client.named("uia-beta");
        client.snapshot("ordinary-pointer-search-select-all");
        // Ordinary tag select-all must remain the edit range after an AT moves
        // focus into that same draft. Do not replace it with SetTextSelection.
        ctrl_key(b'T' as u16);
        let ordinary_tags = client.named("Edit tags");
        owner.write("work, 한글");
        ctrl_v();
        let tag_value = ordinary_tags.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).unwrap();
        wait("ordinary tag draft input", || {
            (tag_value.CurrentValue().ok()? == "work, 한글").then_some(())
        });
        ctrl_key(b'A' as u16);
        let tag_text = ordinary_tags.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId).unwrap();
        wait("ordinary tag draft advertises full selection", || {
            let selection = tag_text.GetSelection().ok()?;
            (selection.Length().ok()? == 1 && selection.GetElement(0).ok()?.GetText(-1).ok()? == "work, 한글").then_some(())
        });
        ordinary_tags.SetFocus().unwrap();
        wait("AT focuses the same selected tag draft", || {
            ordinary_tags.CurrentHasKeyboardFocus().ok()?.as_bool().then_some(())
        });
        owner.write("replaced");
        ctrl_v();
        wait("AT-focused paste replaces the already advertised tag selection", || {
            (tag_value.CurrentValue().ok()? == "replaced").then_some(())
        });
        client.snapshot("ordinary-tag-selection-to-at-paste");
        keyboard(fixture.main, VK_RETURN, 0x1c);
        wait("tag draft committed before history navigation", || {
            client.find_in(&client.root, "Edit tags").is_none().then_some(())
        });
        let row = client.named("uia-alpha 한글");
        row.SetFocus().unwrap();
        wait("row receives AT control focus before pointer search", || {
            row.CurrentHasKeyboardFocus().ok()?.as_bool().then_some(())
        });
        pointer_click_and_type_z(fixture.main, &search);
        let pointer_value = search.GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId).unwrap();
        wait("pointer search accepts input after AT row focus", || {
            (pointer_value.CurrentValue().ok()? == "z").then_some(())
        });
        wait("pointer click moves accessible focus to search", || {
            search.CurrentHasKeyboardFocus().ok()?.as_bool().then_some(())
        });
        client.snapshot("row-focus-pointer-search");
        value(&search, "");
        client.named("uia-alpha 한글");
        client.named("uia-beta");
        click_element(fixture.main, &search);
        value(&search, "uia-alpha");
        let text = search
            .GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId)
            .unwrap();
        wait("search text before Delete", || {
            (text.DocumentRange().ok()?.GetText(-1).ok()? == "uia-alpha").then_some(())
        });
        text.DocumentRange().unwrap().Select().unwrap();
        delete_key(fixture.main);
        let pattern = search
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .unwrap();
        let until = Instant::now() + Duration::from_secs(12);
        loop {
            pump();
            if pattern.CurrentValue().unwrap().to_string().is_empty() { break; }
            if Instant::now() >= until {
                client.editor_failure(fixture.main, &search, "delete-selection-timeout");
                panic!("Delete did not replace the immediately selected search range");
            }
            thread::sleep(Duration::from_millis(20));
        }
        client.named("uia-alpha 한글");
        client.named("uia-beta");
        value(&search, "prefix old suffix");
        wait("search text before partial selection", || {
            (text.DocumentRange().ok()?.GetText(-1).ok()? == "prefix old suffix").then_some(())
        });
        let range = text.DocumentRange().unwrap();
        assert_eq!(
            range
                .MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, 7)
                .unwrap(),
            7
        );
        assert_eq!(
            range
                .MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, -7)
                .unwrap(),
            -7
        );
        assert_eq!(range.GetText(-1).unwrap().to_string(), "old");
        range.Select().unwrap();
        wait("partial search selection", || {
            let selection = text.GetSelection().ok()?;
            (selection.Length().ok()? == 1
                && selection.GetElement(0).ok()?.GetText(-1).ok()? == "old")
                .then_some(())
        });
        owner.write("NEW한글");
        ctrl_v();
        wait("Ctrl+V replaces only selected search text", || {
            (pattern.CurrentValue().ok()? == "prefix NEW한글 suffix").then_some(())
        });
        client.snapshot("editor-selection-paste");
        value(&search, "");
        client.named("uia-alpha 한글");
        client.named("uia-beta");
        let clear = client.named(clipcat::i18n::t(
            clipcat::i18n::Lang::En,
            clipcat::i18n::Msg::TipClear,
        ));
        clear.SetFocus().unwrap();
        wait("Clear receives accessibility focus before Enter", || {
            clear
                .CurrentHasKeyboardFocus()
                .ok()?
                .as_bool()
                .then_some(())
        });
        assert_ne!(
            PostMessageW(
                fixture.main,
                WM_KEYDOWN,
                VK_RETURN as usize,
                ((0x1cu32 << 16) | 1) as isize
            ),
            0
        );
        wait("fresh Enter arms clear confirmation", || {
            (!description(&clear).is_empty()).then_some(())
        });
        for _ in 0..12 {
            assert_ne!(
                PostMessageW(
                    fixture.main,
                    WM_KEYDOWN,
                    VK_RETURN as usize,
                    ((0x1cu32 << 16) | (1 << 30) | 1) as isize
                ),
                0
            );
        }
        let until = Instant::now() + Duration::from_millis(250);
        while Instant::now() < until {
            pump();
            thread::sleep(Duration::from_millis(5));
        }
        client.named("uia-alpha 한글");
        client.named("uia-beta");
        assert!(
            !description(&clear).is_empty(),
            "held Enter repeats must keep confirmation armed"
        );
        client.snapshot("held-clear-confirmation");
        assert_ne!(
            PostMessageW(
                fixture.main,
                WM_KEYUP,
                VK_RETURN as usize,
                ((0x1cu32 << 16) | 0xc0000001) as isize
            ),
            0
        );
        keyboard(fixture.main, VK_RETURN, 0x1c);
        wait("fresh Enter confirms clear", || {
            (client.find_in(&client.root, "uia-alpha 한글").is_none()
                && client.find_in(&client.root, "uia-beta").is_none())
            .then_some(())
        });
        fixture.close();
        let history: serde_json::Value =
            serde_json::from_slice(&fs::read(fixture.directory.join("clips.json")).unwrap())
                .unwrap();
        assert_eq!(
            history["clips"].as_array().unwrap().len(),
            0,
            "clear must require two distinct key presses"
        );
    }
}

#[test]
fn history_scrollbar_range_value_changes_the_visible_page() {
    let Some(_desktop) = desktop_guard() else {
        return;
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        let clips = (0..40)
            .map(|index| {
                json!({"id":index+1,"text":format!("synthetic UIA scroll {index:02}"),
            "source":"Synthetic","ts":1,"pinned":false})
            })
            .collect::<Vec<_>>();
        let mut fixture = Fixture::launch_with(json!(clips), false);
        let client = Client::new(fixture.main, fixture.child.id());
        client.typed("Pet the cat", UIA_ButtonControlTypeId).SetFocus().unwrap();
        invoke(&client.typed("Clipboard", UIA_ButtonControlTypeId));
        client.named("synthetic UIA scroll 00");
        let scrollbar = client.named("Scroll clipboard history");
        assert_eq!(
            scrollbar.CurrentControlType().unwrap(),
            UIA_SliderControlTypeId
        );
        let scroll = scrollbar
            .GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)
            .unwrap();
        let min = scroll.CurrentMinimum().unwrap();
        let max = scroll.CurrentMaximum().unwrap();
        assert_eq!(min, 0.0);
        assert!(max > min);
        assert!(!scroll.CurrentIsReadOnly().unwrap().as_bool());
        scroll.SetValue(max).unwrap();
        wait("UIA scrollbar reaches last page", || {
            (scroll.CurrentValue().ok()? == max).then_some(())
        });
        wait("first history row scrolls outside exposed page", || {
            client
                .find_in(&client.root, "synthetic UIA scroll 00")
                .is_none()
                .then_some(())
        });
        client.named("synthetic UIA scroll 39");
        client.snapshot("history-scroll");
        scroll.SetValue(min).unwrap();
        wait("UIA scrollbar restores first page", || {
            (scroll.CurrentValue().ok()? == min).then_some(())
        });
        client.named("synthetic UIA scroll 00");
        fixture.close();
    }
}

#[cfg(not(feature = "portable"))]
#[test]
fn image_focus_failure_keeps_posted_keyboard_input_responsive_and_preserves_clipboard() {
    let Some(_desktop) = desktop_guard() else {
        return;
    };
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
        let _com = Com;
        let image = clipcat::clip_image::ClipImage::from_pixmap(
            &tiny_skia::Pixmap::new(2048, 1536).unwrap(),
        )
        .unwrap();
        let mut fixture = Fixture::launch_with(
            json!([{"id":1,"text":"","source":"Synthetic","ts":1,"pinned":true,"image":image}]),
            true,
        );
        let editor = Editor::new();
        editor.focus();
        let client = Client::new(fixture.main, fixture.child.id());
        assert_ne!(PostMessageW(fixture.main, WM_MBUTTONUP, 0, 0), 0);
        let search = client.named("Search clipboard history");
        let pattern = search
            .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
            .unwrap();
        wait("empty image panel search", || {
            pattern
                .CurrentValue()
                .ok()?
                .to_string()
                .is_empty()
                .then_some(())
        });
        // Keep the captured HWND valid but impossible to activate. A blocking
        // restore loop used to occupy the UI thread until its 450ms timeout.
        EnableWindow(editor.frame, 0);
        let owner = ClipboardOwner::new();
        let sequence = owner.write("synthetic image focus failure sentinel");
        let began = Instant::now();
        keyboard(fixture.main, VK_RETURN, 0x1c);
        assert_ne!(PostMessageW(fixture.main, WM_CHAR, b'z' as usize, 0), 0);
        let until = began + Duration::from_millis(100);
        loop {
            pump();
            if pattern.CurrentValue().unwrap() == "z" {
                break;
            }
            assert!(
                Instant::now() < until,
                "image focus handoff starved a queued keyboard event for over 100ms"
            );
            thread::sleep(Duration::from_millis(1));
        }
        let reply_ms = began.elapsed().as_secs_f64() * 1000.0;
        assert!(
            reply_ms < 100.0,
            "posted keyboard acknowledgement missed 100ms: {reply_ms:.2}ms"
        );
        let until = Instant::now() + Duration::from_millis(650);
        while Instant::now() < until {
            pump();
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            GetClipboardSequenceNumber(),
            sequence,
            "failed focus must cancel before writing an image"
        );
        assert!(clipboard_matches(
            owner.0,
            "synthetic image focus failure sentinel"
        ));
        client.snapshot("image-focus-failure");
        if let Some(directory) = std::env::var_os("CLIPCAT_ACCESSIBILITY_EVIDENCE") {
            fs::create_dir_all(&directory).unwrap();
            fs::write(
                PathBuf::from(directory).join("image-focus-input-ack.json"),
                json!({"posted_keyboard_ack_ms":reply_ms,
                "budget_ms":100,"failed_focus_preserves_clipboard":true})
                .to_string(),
            )
            .unwrap();
        }
        EnableWindow(editor.frame, 1);
        fixture.close();
    }
}

#[cfg(not(feature = "portable"))]
struct Editor {
    frame: HWND,
    edit: HWND,
    alternate: HWND,
}

#[cfg(not(feature = "portable"))]
impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.frame);
        }
    }
}

#[cfg(not(feature = "portable"))]
impl Editor {
    unsafe fn new() -> Self {
        unsafe extern "system" fn editor_proc(
            hwnd: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
        ) -> LRESULT {
            if msg == WM_SETFOCUS {
                let edit = GetDlgItem(hwnd, 1);
                if !edit.is_null() {
                    SetFocus(edit);
                    return 0;
                }
            }
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        let class = wide(&format!(
            "ClipCatUiaEditor{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.hInstance = module;
        wc.lpfnWndProc = Some(editor_proc);
        wc.lpszClassName = class.as_ptr();
        assert_ne!(RegisterClassW(&wc), 0);
        let frame = CreateWindowExW(
            WS_EX_TOPMOST,
            class.as_ptr(),
            wide("Synthetic UIA paste target").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            40,
            40,
            360,
            160,
            null_mut(),
            null_mut(),
            module,
            std::ptr::null(),
        );
        assert!(!frame.is_null());
        let edit = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | ES_MULTILINE as u32,
            5,
            5,
            300,
            45,
            frame,
            1usize as HMENU,
            module,
            std::ptr::null(),
        );
        assert!(!edit.is_null());
        let alternate = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | ES_MULTILINE as u32,
            5,
            55,
            300,
            45,
            frame,
            2usize as HMENU,
            module,
            std::ptr::null(),
        );
        assert!(!alternate.is_null());
        ShowWindow(frame, SW_SHOWNORMAL);
        Self {
            frame,
            edit,
            alternate,
        }
    }
    unsafe fn focus(&self) {
        SetForegroundWindow(self.frame);
        SetFocus(self.edit);
        pump();
        let mut point = POINT { x: 20, y: 20 };
        assert_ne!(
            windows_sys::Win32::Graphics::Gdi::ClientToScreen(self.edit, &mut point),
            0
        );
        assert_eq!(
            WindowFromPoint(point),
            self.edit,
            "synthetic editor must be unobstructed before clicking"
        );
        SetCursorPos(point.x, point.y);
        let mut inputs: [INPUT; 2] = std::mem::zeroed();
        for (input, flags) in inputs
            .iter_mut()
            .zip([MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP])
        {
            input.r#type = INPUT_MOUSE;
            input.Anonymous.mi.dwFlags = flags;
        }
        assert_eq!(
            SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32),
            2
        );
        wait("synthetic target focus", || {
            (GetForegroundWindow() == self.frame && GetFocus() == self.edit).then_some(())
        });
    }
}

#[cfg(not(feature = "portable"))]
#[test]
fn active_target_child_control_change_before_first_poll_cancels_restore() {
    use production_win_focus::{PasteTarget, PendingRestore, RestoreProgress};
    if let Some(directory) = std::env::var_os("CLIPCAT_RESTORE_BARRIER_DIR") {
        let directory = PathBuf::from(directory);
        let expected = fs::read_to_string(directory.join("editor-a"))
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let target = wait("parent synthetic editor A as external target", || {
            PasteTarget::external().filter(|target| target.control_for_test() as usize == expected)
        });
        let mut restore =
            PendingRestore::begin(target).expect("active target A must begin a handoff");
        fs::write(directory.join("armed-before-first-poll"), []).unwrap();
        let until = Instant::now() + Duration::from_secs(10);
        while !directory.join("poll-now").exists() {
            assert!(
                Instant::now() < until,
                "parent never released the first-poll barrier"
            );
            thread::sleep(Duration::from_millis(2));
        }
        let expected_b = fs::read_to_string(directory.join("editor-b"))
            .unwrap()
            .parse::<usize>()
            .unwrap();
        let current =
            PasteTarget::external().expect("parent editor B must remain external and active");
        assert_eq!(current.control_for_test() as usize, expected_b);
        assert_ne!(
            current, target,
            "the target control must change before the first poll"
        );
        assert!(
            matches!(restore.poll(), RestoreProgress::Cancelled),
            "first poll must revoke a handoff whose active control changed"
        );
        assert_eq!(
            PasteTarget::external(),
            Some(current),
            "cancellation must not force focus from B back to A"
        );
        fs::write(directory.join("cancelled-without-focus-steal"), []).unwrap();
        return;
    }
    let Some(_desktop) = desktop_guard() else {
        return;
    };
    unsafe {
        let editor = Editor::new();
        editor.focus();
        let directory = std::env::temp_dir().join(format!(
            "clipcat-restore-barrier-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&directory).unwrap();
        fs::write(
            directory.join("editor-a"),
            (editor.edit as usize).to_string(),
        )
        .unwrap();
        fs::write(
            directory.join("editor-b"),
            (editor.alternate as usize).to_string(),
        )
        .unwrap();
        struct ChildCleanup(Child, PathBuf);
        impl Drop for ChildCleanup {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
                let _ = fs::remove_dir_all(&self.1);
            }
        }
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "active_target_child_control_change_before_first_poll_cancels_restore",
                "--nocapture",
            ])
            .env("CLIPCAT_RESTORE_BARRIER_DIR", &directory)
            .spawn()
            .unwrap();
        let mut child = ChildCleanup(child, directory);
        wait("child armed before its first focus poll", || {
            assert!(
                child.0.try_wait().unwrap().is_none(),
                "child exited before the first-poll barrier"
            );
            child
                .1
                .join("armed-before-first-poll")
                .exists()
                .then_some(())
        });
        assert_eq!(GetForegroundWindow(), editor.frame);
        assert_eq!(GetFocus(), editor.edit);
        SetFocus(editor.alternate);
        assert_eq!(GetFocus(), editor.alternate);
        fs::write(child.1.join("poll-now"), []).unwrap();
        wait("child cancelled without stealing focus", || {
            if child.1.join("cancelled-without-focus-steal").exists() {
                return Some(());
            }
            assert!(
                child.0.try_wait().unwrap().is_none(),
                "child failed the target-change regression"
            );
            None
        });
        assert!(wait("focus barrier child exit", || child.0.try_wait().unwrap()).success());
        assert_eq!(GetForegroundWindow(), editor.frame);
        assert_eq!(GetFocus(), editor.alternate);
        if let Some(evidence) = std::env::var_os("CLIPCAT_ACCESSIBILITY_EVIDENCE") {
            fs::create_dir_all(&evidence).unwrap();
            fs::write(PathBuf::from(evidence).join("image-first-focus-poll-cancel.json"),
                json!({"changed_before_first_poll":true,"cancelled":true,"focus_stayed_on_editor_b":true}).to_string()).unwrap();
        }
    }
}

#[cfg(not(feature = "portable"))]
unsafe fn native_flyout_paste(fixture: &mut Fixture) {
    let editor = Editor::new();
    editor.focus();
    let frame = editor.frame;
    let edit = editor.edit;
    assert_ne!(PostMessageW(fixture.main, WM_HOTKEY, 1, 0), 0);
    let flyout = wait("native UIA flyout", || {
        own_window(fixture.child.id(), "ClipCat Clipboard")
    });
    let fly = Client::new(flyout, fixture.child.id());
    let row = fly.named("uia-beta");
    row.SetFocus().unwrap();
    fly.snapshot("flyout");
    invoke(&fly.child_named(&row, "Copy clip"));
    wait(
        "flyout UIA copy restores exact synthetic editor and pastes",
        || {
            let mut value = [0u16; 128];
            let len = GetWindowTextW(edit, value.as_mut_ptr(), value.len() as i32);
            (String::from_utf16_lossy(&value[..len as usize]) == "uia-beta"
                && GetForegroundWindow() == frame
                && GetFocus() == edit)
                .then_some(())
        },
    );
    assert!(clipboard_matches(fixture.main, "uia-beta"));
}
