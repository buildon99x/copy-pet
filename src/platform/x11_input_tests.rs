//! Private-Xvfb synthetic input regression; never observes global/user input.
use super::*;
use winit::{platform::x11::EventLoopBuilderExtX11, raw_window_handle::{HasWindowHandle, RawWindowHandle}};

#[test]
#[ignore = "requires an ephemeral CI Xvfb desktop"]
fn x11_function_commands_follow_synthetic_text_input() {
    assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
    struct Fixture {
        pet: Pet, window: Option<Window>, mods: ModifiersState, observed: Vec<String>,
        done: Arc<std::sync::atomic::AtomicBool>, deadline: Instant,
    }
    impl ApplicationHandler for Fixture {
        fn resumed(&mut self, el: &ActiveEventLoop) {
            let window = el.create_window(Window::default_attributes()
                .with_title("ClipCat synthetic X11 input fixture")).unwrap();
            let id = match window.window_handle().unwrap().as_raw() {
                RawWindowHandle::Xlib(handle) => handle.window,
                _ => panic!("private X11 window required"),
            };
            self.window = Some(window);
            let done = self.done.clone();
            std::thread::spawn(move || {
                let run = |args: &[&str]| assert!(std::process::Command::new("xdotool").args(args).status().unwrap().success());
                std::thread::sleep(Duration::from_millis(200));
                let id = id.to_string();
                run(&["windowfocus", "--sync", &id, "type", "--clearmodifiers", "--window", &id, "Linux synthetic"]);
                for key in ["F3", "Down", "F3", "F2"] {
                    if key.starts_with('F') {
                        assert!(std::process::Command::new("python3")
                            .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/x11_test_key.py"))
                            .arg(key).status().unwrap().success());
                    } else { run(&["key", "--clearmodifiers", key]); }
                    std::thread::sleep(Duration::from_millis(250));
                }
                done.store(true, Ordering::Release);
            });
        }
        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
            match event {
                WindowEvent::ModifiersChanged(mods) => self.mods = mods.state(),
                WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                    let ctrl = self.mods.control_key() || self.mods.super_key();
                    // Only this fixture's known commands, no timestamps or shipping diagnostics.
                    if !matches!(event.logical_key, winit::keyboard::Key::Character(_)) {
                        self.observed.push(format!("physical={:?} logical={:?} repeat={} mods={:?}",
                            event.physical_key, event.logical_key, event.repeat, self.mods));
                    }
                    if let Some(nav) = nav_from_key(&event, ctrl, self.mods.shift_key(), self.mods.alt_key()) {
                        self.pet.panel_nav(nav);
                    } else if !ctrl && !self.mods.alt_key() {
                        if let Some(text) = event.text { for ch in text.chars() { self.pet.panel_char(ch); } }
                    }
                }
                _ => {}
            }
        }
        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            assert!(Instant::now() < self.deadline, "synthetic input deadline: {:?}", self.observed);
            if self.done.load(Ordering::Acquire) {
                assert_eq!(self.pet.panel.queue.entries().len(), 2, "{:?}", self.observed);
                assert!(self.pet.panel.queue_open, "{:?}", self.observed);
                el.exit();
            } else { el.set_control_flow(ControlFlow::WaitUntil(Instant::now()+Duration::from_millis(20))); }
        }
    }
    let mut pet = Pet::new(Persist::default());
    pet.clips = crate::clipboard::ClipStore::default();
    for n in 0..3 { pet.on_copy(format!("ClipCat Linux synthetic {n}"), None, None); }
    pet.open_panel();
    let mut builder = EventLoop::builder();
    builder.with_x11().with_any_thread(true);
    let el = builder.build().unwrap();
    let mut fixture = Fixture { pet, window: None, mods: ModifiersState::empty(), observed: Vec::new(),
        done: Arc::new(std::sync::atomic::AtomicBool::new(false)), deadline: Instant::now()+Duration::from_secs(12) };
    el.run_app(&mut fixture).unwrap();
}
