//! Private-Xvfb synthetic input regression; never observes global/user input.
//! Wrap the actual IME-enabled application instead of mirroring its keyboard
//! handler: the shipping surface may also receive IME and focus-synthetic keys.
use super::*;
use serde_json::json;
use winit::{
    platform::x11::EventLoopBuilderExtX11,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
};

#[test]
#[ignore = "requires an ephemeral CI Xvfb desktop"]
fn x11_function_commands_follow_synthetic_text_input() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert!(std::env::var("DISPLAY").is_ok_and(|display| display != ":0" && display != ":0.0"));

    struct Fixture {
        app: PortableApp,
        observed: Vec<serde_json::Value>,
        typed: Arc<std::sync::atomic::AtomicBool>,
        query_ack: Arc<std::sync::atomic::AtomicBool>,
        done: Arc<std::sync::atomic::AtomicBool>,
        controlled_focus: bool,
        synthetic_seen: Arc<std::sync::atomic::AtomicBool>,
        keys_released: Arc<std::sync::atomic::AtomicBool>,
        release_ack: Arc<std::sync::atomic::AtomicBool>,
        focus_sync_query: Option<String>,
        focus_prelude_ordinary_l_presses: Option<usize>,
        deadline: Instant,
        evidence: std::path::PathBuf,
    }
    impl Fixture {
        fn save(&self) {
            std::fs::create_dir_all(&self.evidence).unwrap();
            std::fs::write(
                self.evidence.join("production-x11-input.json"),
                serde_json::to_vec_pretty(&json!({
                    "production_ime_enabled_surface": true,
                    "query": self.app.pet.panel.query,
                    "expected_query": "Linux synthetic",
                    "visible_matches": self.app.pet.panel.visible(&self.app.pet.clips).len(),
                    "queued_items": self.app.pet.panel.queue.entries().len(),
                    "queue_open": self.app.pet.panel.queue_open,
                    "query_acknowledged": self.query_ack.load(Ordering::Acquire),
                    "driver_done": self.done.load(Ordering::Acquire),
                    "controlled_focus_sync": self.controlled_focus,
                    "focus_sync_query": self.focus_sync_query,
                    "focus_prelude_ordinary_l_presses": self.focus_prelude_ordinary_l_presses,
                    "synthetic_focus_key_seen": self.synthetic_seen.load(Ordering::Acquire),
                    "events": self.observed,
                }))
                .unwrap(),
            )
            .unwrap();
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            self.save();
        }
    }
    impl ApplicationHandler<HotkeyEvent> for Fixture {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            self.app.resumed(el);
            let window = self.app.window.as_ref().expect("production X11 window");
            let id = match window.window_handle().unwrap().as_raw() {
                RawWindowHandle::Xlib(handle) => handle.window,
                RawWindowHandle::Xcb(handle) => handle.window.get().into(),
                _ => panic!("private X11 window required"),
            };
            let done = self.done.clone();
            let typed = self.typed.clone();
            let query_ack = self.query_ack.clone();
            let controlled_focus = self.controlled_focus;
            let synthetic_seen = self.synthetic_seen.clone();
            let keys_released = self.keys_released.clone();
            let release_ack = self.release_ack.clone();
            std::thread::spawn(move || {
                let run = |args: &[&str]| {
                    assert!(std::process::Command::new("xdotool")
                        .args(args)
                        .status()
                        .unwrap()
                        .success())
                };
                // Same panel-opening and typing path as validate_linux_workflows.py.
                // Do not add an input retry or alter its --window delivery mode.
                std::thread::sleep(Duration::from_millis(200));
                let id = id.to_string();
                run(&["mousemove", "--window", &id, "110", "150", "click", "2"]);
                std::thread::sleep(Duration::from_millis(500));
                if controlled_focus {
                    held_character_focus(id.parse().unwrap(), &synthetic_seen);
                    keys_released.store(true, Ordering::Release);
                    let until = Instant::now() + Duration::from_secs(8);
                    while !release_ack.load(Ordering::Acquire) {
                        assert!(
                            Instant::now() < until,
                            "focus-state query acknowledgement missing"
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
                run(&[
                    "windowfocus",
                    "--sync",
                    &id,
                    "type",
                    "--clearmodifiers",
                    "--window",
                    &id,
                    "Linux synthetic",
                ]);
                std::thread::sleep(Duration::from_millis(500));
                typed.store(true, Ordering::Release);
                let until = Instant::now() + Duration::from_secs(8);
                while !query_ack.load(Ordering::Acquire) {
                    assert!(
                        Instant::now() < until,
                        "production surface never acknowledged the exact query"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
                if controlled_focus {
                    done.store(true, Ordering::Release);
                    return;
                }
                for key in ["F3", "Down", "F3", "F2"] {
                    if key.starts_with('F') {
                        assert!(std::process::Command::new("python3")
                            .arg(
                                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                                    .join("scripts/x11_test_key.py")
                            )
                            .arg(key)
                            .status()
                            .unwrap()
                            .success());
                    } else {
                        run(&["key", "--clearmodifiers", key]);
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                done.store(true, Ordering::Release);
            });
        }
        fn user_event(&mut self, el: &ActiveEventLoop, event: HotkeyEvent) {
            self.app.user_event(el, event);
        }
        fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
            // Only events delivered to this test's own production window, on a
            // private CI X server, containing the fixed synthetic phrase above.
            // No global hooks, activity counter, or shipping log is introduced.
            if self.observed.len() < 256 {
                let entry = match &event {
                    WindowEvent::KeyboardInput {
                        event,
                        is_synthetic,
                        ..
                    } => Some(json!({
                        "kind": "key", "state": format!("{:?}", event.state),
                        "physical": format!("{:?}", event.physical_key),
                        "logical": format!("{:?}", event.logical_key),
                        "text": event.text.as_deref(), "repeat": event.repeat,
                        "is_synthetic": is_synthetic,
                    })),
                    WindowEvent::Ime(event) => {
                        Some(json!({"kind": "ime", "event": format!("{event:?}")}))
                    }
                    WindowEvent::Focused(focused) => {
                        Some(json!({"kind": "focus", "focused": focused}))
                    }
                    _ => None,
                };
                if let Some(entry) = entry {
                    self.observed.push(entry);
                }
            }
            let focus_key = matches!(&event, WindowEvent::KeyboardInput {
                event, is_synthetic: true, ..
            } if event.state == ElementState::Pressed && event.physical_key == PhysicalKey::Code(KeyCode::KeyL));
            self.app.window_event(el, id, event);
            if self.controlled_focus && focus_key {
                self.synthetic_seen.store(true, Ordering::Release);
            }
        }
        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            self.app.about_to_wait(el);
            assert!(
                Instant::now() < self.deadline,
                "production X11 input deadline: {:?}",
                self.observed
            );
            if self.controlled_focus
                && self.keys_released.load(Ordering::Acquire)
                && !self.release_ack.load(Ordering::Acquire)
            {
                self.focus_sync_query = Some(self.app.pet.panel.query.clone());
                let ordinary = self
                    .observed
                    .iter()
                    .filter(|entry| {
                        entry["kind"] == "key"
                            && entry["physical"] == "Code(KeyL)"
                            && entry["state"] == "Pressed"
                            && entry["is_synthetic"] == false
                    })
                    .count();
                self.focus_prelude_ordinary_l_presses = Some(ordinary);
                self.save();
                assert_eq!(
                    ordinary, 0,
                    "controlled focus prelude must not deliver an ordinary KeyL to the app"
                );
                assert!(
                    self.synthetic_seen.load(Ordering::Acquire),
                    "focus-state key acknowledgement is required"
                );
                self.release_ack.store(true, Ordering::Release);
            }
            if self.typed.load(Ordering::Acquire) && !self.query_ack.load(Ordering::Acquire) {
                self.save();
                assert_eq!(
                    self.app.pet.panel.query, "Linux synthetic",
                    "exact production search before any queue commands; events={:?}",
                    self.observed
                );
                assert_eq!(
                    self.app.pet.panel.visible(&self.app.pet.clips).len(),
                    3,
                    "all synthetic rows must match before F3"
                );
                if self.controlled_focus {
                    assert_eq!(
                        self.focus_sync_query.as_deref(),
                        Some(""),
                        "focus-state key synchronization must not insert search text"
                    );
                }
                self.query_ack.store(true, Ordering::Release);
            }
            if self.done.load(Ordering::Acquire) {
                self.save();
                assert_eq!(
                    self.app.pet.panel.query, "Linux synthetic",
                    "search changed during queue commands: {:?}",
                    self.observed
                );
                assert_eq!(
                    self.app.pet.panel.queue.entries().len(),
                    if self.controlled_focus { 0 } else { 2 },
                    "{:?}",
                    self.observed
                );
                assert_eq!(
                    self.app.pet.panel.queue_open, !self.controlled_focus,
                    "{:?}",
                    self.observed
                );
                el.exit();
            } else {
                el.set_control_flow(ControlFlow::WaitUntil(
                    Instant::now() + Duration::from_millis(20),
                ));
            }
        }
    }

    let mut builder = EventLoop::<HotkeyEvent>::with_user_event();
    builder.with_x11().with_any_thread(true);
    let el = builder.build().unwrap();
    let hotkey = RegisteredHotkey::new(el.create_proxy());
    let mut pet = Pet::new(Persist {
        auto_update: false,
        sound_mode: 0,
        onboarded: true,
        lang: "ko".into(),
        hotkey: "ctrl+alt+9".into(),
        ..Persist::default()
    });
    pet.clips = crate::clipboard::ClipStore::default();
    for n in 0..3 {
        pet.on_copy(format!("ClipCat Linux synthetic {n}"), None, None);
    }
    let (_tx, rx) = std::sync::mpsc::channel();
    let mut app = PortableApp::new(pet, rx, Arc::new(Mutex::new(None)), hotkey, String::new());
    app.apply_new_hotkey("ctrl+alt+9");
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let evidence = std::path::PathBuf::from(
        std::env::var_os("RUNNER_TEMP").expect("ephemeral CI evidence directory"),
    )
    .join("clipcat-linux-validation")
    .join(format!("production-input-{}-{nonce}", std::process::id()));
    let controlled_focus = std::env::var("CLIPCAT_X11_FOCUS_SYNC_CASE").as_deref() == Ok("1");
    let mut fixture = Fixture {
        app,
        observed: Vec::new(),
        typed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        query_ack: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        done: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        controlled_focus,
        synthetic_seen: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        keys_released: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        release_ack: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        focus_sync_query: None,
        focus_prelude_ordinary_l_presses: None,
        deadline: Instant::now() + Duration::from_secs(if controlled_focus { 25 } else { 15 }),
        evidence,
    };
    el.run_app(&mut fixture).unwrap();
}

/// Hold known output keys on PointerRoot, then focus the fixture until winit
/// reports its synthetic pressed-key synchronization. Drop balances both keys
/// on every exit, including a failed acknowledgement, before ordinary typing.
fn held_character_focus(window: std::ffi::c_ulong, seen: &std::sync::atomic::AtomicBool) {
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
    #[link(name = "X11")]
    extern "C" {
        fn XOpenDisplay(name: *const c_char) -> *mut c_void;
        fn XCloseDisplay(display: *mut c_void) -> c_int;
        fn XSetInputFocus(
            display: *mut c_void,
            focus: c_ulong,
            revert: c_int,
            time: c_ulong,
        ) -> c_int;
        fn XDefaultRootWindow(display: *mut c_void) -> c_ulong;
        fn XWarpPointer(
            display: *mut c_void,
            source: c_ulong,
            destination: c_ulong,
            source_x: c_int,
            source_y: c_int,
            source_width: c_uint,
            source_height: c_uint,
            destination_x: c_int,
            destination_y: c_int,
        ) -> c_int;
        fn XQueryPointer(
            display: *mut c_void,
            window: c_ulong,
            root: *mut c_ulong,
            child: *mut c_ulong,
            root_x: *mut c_int,
            root_y: *mut c_int,
            window_x: *mut c_int,
            window_y: *mut c_int,
            mask: *mut c_uint,
        ) -> c_int;
        fn XGetInputFocus(display: *mut c_void, focus: *mut c_ulong, revert: *mut c_int) -> c_int;
        fn XKeysymToKeycode(display: *mut c_void, symbol: c_ulong) -> u8;
        fn XSync(display: *mut c_void, discard: c_int) -> c_int;
    }
    #[link(name = "Xtst")]
    extern "C" {
        fn XTestFakeKeyEvent(
            display: *mut c_void,
            code: c_uint,
            pressed: c_int,
            delay: c_ulong,
        ) -> c_int;
    }
    struct Held {
        display: *mut c_void,
        shift: u8,
        letter: u8,
        shift_down: bool,
        letter_down: bool,
    }
    impl Drop for Held {
        fn drop(&mut self) {
            // SAFETY: this guard exclusively owns its X11 connection. Release
            // only the fixed synthetic keys successfully pressed by this test.
            unsafe {
                if self.letter_down {
                    XTestFakeKeyEvent(self.display, self.letter.into(), 0, 0);
                }
                if self.shift_down {
                    XTestFakeKeyEvent(self.display, self.shift.into(), 0, 0);
                }
                XSync(self.display, 0);
                XCloseDisplay(self.display);
            }
        }
    }
    // SAFETY: the caller is the opt-in private-Xvfb fixture. No keyboard state
    // is observed globally; this emits known test keys and own-window focus.
    unsafe {
        let display = XOpenDisplay(std::ptr::null());
        assert!(!display.is_null(), "private Xvfb display");
        let mut held = Held {
            display,
            shift: XKeysymToKeycode(display, 0xffe1),
            letter: XKeysymToKeycode(display, b'l'.into()),
            shift_down: false,
            letter_down: false,
        };
        assert!(
            held.shift != 0 && held.letter != 0,
            "fixed synthetic key mappings"
        );
        // PointerRoot dispatches to the window under the cursor. Move outside
        // the app first and prove that this private root point has no child;
        // otherwise the initial held L would be a legitimate app key press.
        let root = XDefaultRootWindow(display);
        XWarpPointer(display, 0, root, 0, 0, 0, 0, 1, 1);
        XSync(display, 0);
        let (mut returned_root, mut child) = (0, 0);
        let (mut root_x, mut root_y, mut window_x, mut window_y, mut mask) = (0, 0, 0, 0, 0);
        assert_ne!(
            XQueryPointer(
                display,
                root,
                &mut returned_root,
                &mut child,
                &mut root_x,
                &mut root_y,
                &mut window_x,
                &mut window_y,
                &mut mask
            ),
            0
        );
        assert_eq!(
            (returned_root, child, root_x, root_y),
            (root, 0, 1, 1),
            "empty private root point"
        );
        assert_eq!(
            mask & (1 | 4 | 8 | 64),
            0,
            "controlled prelude starts without command modifiers held"
        );
        XSetInputFocus(display, 1, 0, 0);
        XSync(display, 0);
        let (mut focused, mut revert) = (0, 0);
        XGetInputFocus(display, &mut focused, &mut revert);
        assert_eq!(
            focused, 1,
            "PointerRoot must be established before pressing the held test keys"
        );
        assert_ne!(XTestFakeKeyEvent(display, held.shift.into(), 1, 0), 0);
        held.shift_down = true;
        assert_ne!(XTestFakeKeyEvent(display, held.letter.into(), 1, 0), 0);
        held.letter_down = true;
        XSetInputFocus(display, window, 0, 0);
        XSync(display, 0);
        let until = Instant::now() + Duration::from_secs(8);
        while !seen.load(Ordering::Acquire) {
            assert!(
                Instant::now() < until,
                "winit never reported the held-key focus synchronization"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[test]
#[ignore = "requires an ephemeral CI Xvfb desktop"]
fn x11_focus_state_sync_never_adds_search_text() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    assert!(std::env::var("DISPLAY").is_ok_and(|display| display != ":0" && display != ":0.0"));
    struct ReleaseOnChildExit;
    impl Drop for ReleaseOnChildExit {
        fn drop(&mut self) {
            // Also balance fixed test keys if the child process unwinds its UI
            // thread before the output-driver thread's own RAII guard can run.
            let _ = std::process::Command::new("xdotool")
                .args(["keyup", "l", "Shift_L"])
                .status();
        }
    }
    let _release = ReleaseOnChildExit;
    // winit permits one event loop per process. Run the actual application
    // fixture in a fresh child, on this same private CI X server, with a
    // separate deterministic focus prelude. The ordinary workflow is unchanged.
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--exact",
            "platform::portable::x11_input_tests::x11_function_commands_follow_synthetic_text_input", "--nocapture"])
        .env("CLIPCAT_X11_FOCUS_SYNC_CASE", "1").status().unwrap();
    assert!(
        status.success(),
        "production focus synchronization inserted text; inspect production-input evidence"
    );
}
