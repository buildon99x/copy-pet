//! Own-window UIA bridge. AT callbacks never borrow Pet or execute output on
//! a foreign thread; actions return to the window's message queue.

use crate::accessibility::{Command, Model, Surface};
use crate::pet::Pet;
use accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::PostMessageW};

pub const WM_ACCESSIBILITY: u32 = 0x8000 + 7;

struct Activation {
    active: Arc<AtomicBool>,
    needs_full: Arc<AtomicBool>,
    hwnd: usize,
}
impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.active.store(true, Ordering::Release);
        self.needs_full.store(true, Ordering::Release);
        // Request a fresh tree on the owner loop. No cached tree from startup
        // can leak a now-hidden control or fail to expose a newly opened panel.
        unsafe {
            PostMessageW(self.hwnd as HWND, WM_ACCESSIBILITY, 0, 0);
        }
        None
    }
}
struct Actions {
    tx: mpsc::SyncSender<ActionRequest>,
    hwnd: usize,
}
impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        let Some(request) = crate::accessibility::bound_action_request(request) else {
            return;
        };
        if self.tx.try_send(request).is_ok() {
            // SAFETY: HWND is only used as an opaque message destination. A
            // destroyed window rejects this message; no Pet pointer crosses threads.
            unsafe {
                PostMessageW(self.hwnd as HWND, WM_ACCESSIBILITY, 0, 0);
            }
        }
    }
}

pub struct Bridge {
    adapter: accesskit_windows::SubclassingAdapter,
    model: Model,
    surface: Surface,
    active: Arc<AtomicBool>,
    needs_full: Arc<AtomicBool>,
    rx: mpsc::Receiver<ActionRequest>,
}
impl Bridge {
    /// The owner calls this before first showing the window.
    pub fn new(hwnd: HWND, pet: &Pet, surface: Surface) -> Self {
        let mut model = Model::new();
        let _ = model.update(pet, surface);
        let active = Arc::new(AtomicBool::new(false));
        let needs_full = Arc::new(AtomicBool::new(true));
        let (tx, rx) = mpsc::sync_channel(32);
        let adapter = accesskit_windows::SubclassingAdapter::new(
            accesskit_windows::HWND(hwnd),
            Activation {
                active: active.clone(),
                needs_full: needs_full.clone(),
                hwnd: hwnd as usize,
            },
            Actions {
                tx,
                hwnd: hwnd as usize,
            },
        );
        Self {
            adapter,
            model,
            surface,
            active,
            needs_full,
            rx,
        }
    }
    pub fn update(&mut self, pet: &Pet) {
        self.model.sync_focus(pet, self.surface);
        let active = self.active.load(Ordering::Acquire);
        if !active && !self.model.has_focus() {
            return;
        }
        if self.needs_full.swap(false, Ordering::AcqRel) {
            self.model.invalidate();
        }
        let Some(update) = self.model.update_if_changed(pet, self.surface) else {
            return;
        };
        if active {
            if let Some(events) = self.adapter.update_if_active(|| update) {
                events.raise();
            }
        }
    }
    pub fn command(&mut self, pet: &Pet) -> Option<Command> {
        while let Ok(request) = self.rx.try_recv() {
            if let Some(command) = self.model.action(pet, self.surface, &request) {
                return Some(command);
            }
        }
        None
    }
    pub fn key(
        &mut self,
        pet: &Pet,
        key: u16,
        ctrl: bool,
        shift: bool,
        repeat: bool,
    ) -> (bool, Option<Command>) {
        self.update(pet);
        if key == 0x75 && ctrl {
            return (true, self.model.move_focus(pet, self.surface, shift));
        }
        if key == 0x41 && ctrl {
            // Preserve the ordinary tag editor's existing selection rendering.
            if !self.model.has_focus() && pet.panel.tag_edit.is_some() {
                return (false, None);
            }
            return (self.model.select_all(pet, self.surface), None);
        }
        let editor_key = match key {
            0x08 => Some(crate::panel::NavKey::Backspace),
            0x2e => Some(crate::panel::NavKey::Delete),
            0x25 => Some(crate::panel::NavKey::Left),
            0x27 => Some(crate::panel::NavKey::Right),
            0x24 => Some(crate::panel::NavKey::Home),
            0x23 => Some(crate::panel::NavKey::End),
            0x26 => Some(crate::panel::NavKey::Up),
            0x28 => Some(crate::panel::NavKey::Down),
            0x21 => Some(crate::panel::NavKey::PageUp),
            0x22 => Some(crate::panel::NavKey::PageDown),
            _ => None,
        };
        if let Some(key) = editor_key {
            let result = self.model.scroll_key(pet, self.surface, key);
            if result.0 {
                return result;
            }
            let result = self.model.editor_key(pet, self.surface, key, shift);
            if result.0 {
                return result;
            }
        }
        if !self.model.has_focus() {
            return (false, None);
        }
        if repeat && matches!(key, 0x0d | 0x20) {
            return (true, None);
        }
        let command = match key {
            0x09 => self.model.move_focus(pet, self.surface, shift),
            0x1b => {
                self.model.clear_focus();
                return (false, None);
            }
            0x41 if ctrl => {
                return (self.model.select_all(pet, self.surface), None);
            }
            0x08 => self.model.backspace(pet, self.surface),
            0x0d => self.model.activate(pet, self.surface),
            0x20 => {
                let action = self.model.activate(pet, self.surface);
                if action.is_none() {
                    return (false, None);
                }
                action
            }
            _ => return (false, None),
        };
        (command.is_some() || key == 0x09, command)
    }
    pub fn character(&mut self, pet: &Pet, c: char) -> (bool, Option<Command>) {
        self.update(pet);
        let command = if c.is_control() {
            None
        } else {
            self.model.text_input(pet, self.surface, &c.to_string())
        };
        (self.model.has_focus() || command.is_some(), command)
    }
    pub fn paste(&mut self, pet: &Pet, text: &str) -> (bool, Option<Command>) {
        self.update(pet);
        if !self.model.editor_focused(pet, self.surface) {
            return (false, None);
        }
        (true, self.model.text_input(pet, self.surface, text))
    }
    pub fn pointer(&mut self, pet: &Pet, x: f32, y: f32) {
        self.model
            .pointer_focus(pet, self.surface, f64::from(x), f64::from(y));
    }
    pub fn draw_focus(&mut self, pet: &Pet, pm: &mut tiny_skia::Pixmap) {
        self.model.draw_editor_selection(pet, self.surface, pm, 1.0);
        let Some(r) = self.model.focused_bounds(pet, self.surface) else {
            return;
        };
        let Some(rect) = tiny_skia::Rect::from_xywh(
            r.x0 as f32 + 1.0,
            r.y0 as f32 + 1.0,
            (r.width() as f32 - 2.0).max(1.0),
            (r.height() as f32 - 2.0).max(1.0),
        ) else {
            return;
        };
        let path = tiny_skia::PathBuilder::from_rect(rect);
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(24, 94, 168, 255);
        pm.stroke_path(
            &path,
            &paint,
            &tiny_skia::Stroke {
                width: 2.0,
                ..Default::default()
            },
            tiny_skia::Transform::identity(),
            None,
        );
    }
    pub fn discard_requests(&mut self) {
        while self.rx.try_recv().is_ok() {}
    }
}
