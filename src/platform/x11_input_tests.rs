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
            self.app.window_event(el, id, event);
        }
        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            self.app.about_to_wait(el);
            assert!(
                Instant::now() < self.deadline,
                "production X11 input deadline: {:?}",
                self.observed
            );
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
                    2,
                    "{:?}",
                    self.observed
                );
                assert!(self.app.pet.panel.queue_open, "{:?}", self.observed);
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
    let mut fixture = Fixture {
        app,
        observed: Vec::new(),
        typed: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        query_ack: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        done: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        deadline: Instant::now() + Duration::from_secs(15),
        evidence,
    };
    el.run_app(&mut fixture).unwrap();
}
