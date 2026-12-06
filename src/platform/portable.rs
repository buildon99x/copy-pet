//! Portable winit backend with registered OS shortcuts (ADR-0020).
//! Clipboard observation is independent of shortcut registration. rdev is used
//! only to synthesize optional paste output; no keyboard or mouse monitoring.
//! macOS presents transparent CALayers; Linux/Windows portable use softbuffer.
//! Middle click and local C open history even if global registration fails.

use crate::capture_policy::SourceEpoch;
use crate::clipboard::RichFormats;
use crate::hotkey::Hotkey;
use super::registered_hotkey::{HotkeyEvent, RegisteredHotkey};
use crate::hotkey::Registration;
use crate::panel::{self, fit_delta, NavKey, Rect};
use crate::pet::{ClipPick, Pet};
use crate::viewport::Density;
use crate::accessibility::{Command as AccessibilityCommand, Model as AccessibilityModel, Surface as AccessibilitySurface};
use accesskit::{ActionHandler, ActionRequest, ActivationHandler, DeactivationHandler, TreeUpdate};

/// A clipboard observation handed from the watcher thread to the main loop:
/// the plain text plus any rich formats the platform could read (macOS only;
/// Linux/arboard is text-only, so `formats` is always `None` there).
struct ClipCapture {
    capture_epoch: u64,
    policy: SourceEpoch,
    source: Option<String>,
    text: String,
    formats: Option<RichFormats>,
}
impl ClipCapture {
    fn deliver(self, pet: &mut Pet) {
        if self.capture_epoch == pet.capture_epoch.load(Ordering::Acquire) && self.policy.allows(self.source.as_deref()) {
            pet.on_copy_rich(self.text, self.source, None, self.formats);
        }
    }
}

use crate::state::{Persist};
#[cfg(not(target_os = "macos"))]
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
#[cfg(target_os = "macos")]
use winit::dpi::LogicalSize;

use winit::event::{ElementState, Ime, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use winit::window::{Window, WindowId, WindowLevel};

fn window_density(window: &Window) -> Density {
    #[cfg(target_os = "macos")]
    { Density::new(window.scale_factor()) }
    #[cfg(not(target_os = "macos"))]
    { let _ = window; Density::new(1.0) }
}
const TICK: Duration = Duration::from_millis(33);
/// Clipboard poll cadence (arboard has no change notifications).
const CLIP_POLL: Duration = Duration::from_millis(400);

struct AccessibilityActivation {
    active: Arc<std::sync::atomic::AtomicBool>,
    needs_full: Arc<std::sync::atomic::AtomicBool>,
}
impl ActivationHandler for AccessibilityActivation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        self.active.store(true, Ordering::Release);
        self.needs_full.store(true, Ordering::Release);
        // The normal 33ms UI tick publishes a current complete tree. Never
        // supply a stale creation-time tree from an accessibility callback.
        None
    }
}
struct AccessibilityActions(std::sync::mpsc::SyncSender<ActionRequest>);
impl ActionHandler for AccessibilityActions {
    fn do_action(&mut self, request: ActionRequest) {
        if let Some(request) = crate::accessibility::bound_action_request(request) {
            let _ = self.0.try_send(request);
        }
    }
}
struct AccessibilityDeactivation(Arc<std::sync::atomic::AtomicBool>);
impl DeactivationHandler for AccessibilityDeactivation {
    fn deactivate_accessibility(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
/// Own-window adapter only: assistive callbacks return requests to the UI
/// thread, where the shared model validates them against the visible surface.
struct AccessibilityBridge {
    adapter: accesskit_winit::Adapter,
    model: AccessibilityModel,
    surface: AccessibilitySurface,
    active: Arc<std::sync::atomic::AtomicBool>,
    needs_full: Arc<std::sync::atomic::AtomicBool>,
    requests: Receiver<ActionRequest>,
}
impl AccessibilityBridge {
    fn new(event_loop: &ActiveEventLoop, window: &Window, surface: AccessibilitySurface) -> Self {
        let active = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let needs_full = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, requests) = std::sync::mpsc::sync_channel(32);
        let adapter = accesskit_winit::Adapter::with_direct_handlers(
            event_loop,
            window,
            AccessibilityActivation {
                active: active.clone(),
                needs_full: needs_full.clone(),
            },
            AccessibilityActions(tx),
            AccessibilityDeactivation(active.clone()),
        );
        Self {
            adapter,
            model: AccessibilityModel::new(),
            surface,
            active,
            needs_full,
            requests,
        }
    }
    fn update(&mut self, pet: &Pet) {
        self.model.sync_focus(pet,self.surface);
        if !self.active.load(Ordering::Acquire) {
            return;
        }
        if self.needs_full.swap(false, Ordering::AcqRel) {
            self.model.invalidate();
        }
        if let Some(update) = self.model.update_if_changed(pet, self.surface) {
            self.adapter.update_if_active(|| update);
        }
    }
    fn command(&mut self, pet: &Pet) -> Option<Option<AccessibilityCommand>> {
        // Distinguish an invalid request from an empty queue so the caller can
        // drain exactly one bounded batch, including rejected stale requests.
        let request = self.requests.try_recv().ok()?;
        Some(self.model.action(pet, self.surface, &request))
    }
    fn key(
        &mut self,
        pet: &Pet,
        event: &winit::event::KeyEvent,
        mods: ModifiersState,
    ) -> (bool, Option<AccessibilityCommand>) {
        self.model.sync_focus(pet,self.surface);
        let PhysicalKey::Code(key) = event.physical_key else {
            return (false, None);
        };
        let ctrl = mods.control_key() || mods.super_key();
        if key == KeyCode::F6 && ctrl && !mods.alt_key() && !mods.shift_key() && !event.repeat {
            return (true, self.model.move_focus(pet, self.surface, false));
        }
        if key==KeyCode::KeyA&&ctrl {
            // Ordinary tag editing already owns select-all highlighting and
            // replacement in Panel; keep that established input path.
            if !self.model.has_focus()&&pet.panel.tag_edit.is_some(){return(false,None);}
            return(self.model.select_all(pet,self.surface),None);
        }
        let editor_key = match key {
            KeyCode::Delete => Some(NavKey::Delete),
            KeyCode::Backspace => Some(NavKey::Backspace),
            KeyCode::ArrowLeft => Some(NavKey::Left),
            KeyCode::ArrowRight => Some(NavKey::Right),
            KeyCode::ArrowUp => Some(NavKey::Up),
            KeyCode::ArrowDown => Some(NavKey::Down),
            KeyCode::PageUp => Some(NavKey::PageUp),
            KeyCode::PageDown => Some(NavKey::PageDown),
            KeyCode::Home => Some(NavKey::Home),
            KeyCode::End => Some(NavKey::End),
            KeyCode::KeyA if ctrl => Some(NavKey::SelectAll),
            _ => None,
        };
        if let Some(key) = editor_key {
            let result=self.model.scroll_key(pet,self.surface,key);if result.0{return result;}
            let result = self
                .model
                .editor_key(pet, self.surface, key, mods.shift_key());
            if result.0 {
                return result;
            }
        }
        if !self.model.has_focus() {return(false,None);}
        if event.repeat && matches!(key, KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space) {
            return (true, None);
        }
        let command = match key {
            KeyCode::Tab => self.model.move_focus(pet, self.surface, mods.shift_key()),
            KeyCode::Escape => {
                self.model.clear_focus();
                return (true, None);
            }
            KeyCode::KeyA if ctrl => return (self.model.select_all(pet, self.surface), None),
            KeyCode::Backspace => self.model.backspace(pet, self.surface),
            KeyCode::Enter | KeyCode::NumpadEnter => self.model.activate(pet, self.surface),
            KeyCode::Space => self.model.activate(pet, self.surface),
            _ => return (false, None),
        };
        (command.is_some() || key == KeyCode::Tab, command)
    }
    fn text(&mut self, pet: &Pet, text: &str) -> (bool, Option<AccessibilityCommand>) {
        self.model.sync_focus(pet,self.surface);
        let command=self.model.text_input(pet,self.surface,text);
        (self.model.has_focus()||command.is_some(),command)
    }
    fn draw_focus(&mut self, pet: &Pet, pm: &mut tiny_skia::Pixmap, density: Density) {
        self.model.draw_editor_selection(pet,self.surface,pm,density.scale());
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
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(24, 94, 168, 255);
        pm.stroke_path(
            &tiny_skia::PathBuilder::from_rect(rect),
            &paint,
            &tiny_skia::Stroke {
                width: 2.0,
                ..Default::default()
            },
            tiny_skia::Transform::from_scale(density.scale(), density.scale()),
            None,
        );
        let logical_w = pm.width() as f32 / density.scale();
        let logical_h = pm.height() as f32 / density.scale();
        let hint = crate::sysfont::truncate_to_width(
            crate::i18n::accessibility(pet.lang(), crate::i18n::AccessibilityText::KeyboardMode),
            1.15,
            logical_w - 12.0,
        );
        crate::sysfont::draw(
            pm,
            &hint,
            6.0,
            (logical_h - 11.0).max(0.0),
            1.15,
            (24, 74, 124, 255),
            tiny_skia::Transform::from_scale(density.scale(), density.scale()),
        );
    }
}

#[cfg(not(target_os = "macos"))]
type Surface = softbuffer::Surface<Rc<Window>, Rc<Window>>;
/// Identity of a successful local write: native generation or verified X11 owner.
#[cfg(not(windows))]
type Suppress = Arc<Mutex<Option<isize>>>;
#[cfg(windows)]
type Suppress = Arc<Mutex<Option<super::win_privacy::ClipboardIdentity>>>;

struct PortableApp {
    pet: Pet,
    accessibility: Option<AccessibilityBridge>,
    window: Option<Rc<Window>>,
    // Presentation: softbuffer (opaque card) everywhere except macOS, which
    // uses a transparent CALayer presenter instead (ADR-0003 / LNR-0001).
    #[cfg(not(target_os = "macos"))]
    _context: Option<softbuffer::Context<Rc<Window>>>,
    #[cfg(not(target_os = "macos"))]
    surface: Option<Surface>,
    #[cfg(target_os = "macos")]
    presenter: Option<super::mac_present::Presenter>,
    pm: tiny_skia::Pixmap,
    density: Density,
    w: u32,
    h: u32,
    last_frame: Instant,
    // clipboard
    clip_rx: Receiver<ClipCapture>,
    suppress: Suppress,
    hotkey: RegisteredHotkey,
    queue_active: Option<u8>,
    #[cfg(not(target_os = "macos"))]
    staged_plain: Option<bool>,
    hotkey_label: String,
    #[cfg(not(target_os = "macos"))]
    privacy_source: Option<String>,
    // interaction
    cursor: PhysicalPosition<f64>,
    mouse_down: bool,
    dragging: bool,
    /// A panel-card drag (header move / grip resize) is in progress; deltas
    /// are tracked in *screen* coordinates because the window itself moves
    /// and resizes under the pointer while the card is dragged.
    panel_dragging: bool,
    /// A cat-body drag while the panel is open: the cat slides and the card
    /// stays pixel-fixed. Tracked in screen coordinates (`drag_screen`), like
    /// the card drag, since the window moves under the pointer.
    cat_drag: bool,
    drag_screen: (f64, f64),
    press_pos: PhysicalPosition<f64>,
    /// Live keyboard modifiers (for Ctrl+P / Ctrl+Z / Ctrl+digits in the panel).
    mods: ModifiersState,
    /// The caret-anchored clipboard flyout's own window (macOS only — Win+V
    /// parity). The hotkey opens the panel here, at the text caret, leaving
    /// the cat window untouched. Created lazily on first use. Linux/Windows-
    /// portable keep the embedded (cat-window) panel for the hotkey.
    #[cfg(target_os = "macos")]
    flyout: Option<Flyout>,
    #[cfg(target_os = "macos")]
    paste_target: Option<i32>,
    #[cfg(target_os = "macos")]
    last_external_pid: Option<i32>,
    #[cfg(target_os = "macos")]
    pending_paste: Option<(i32, Instant, Instant, bool, isize)>,
}

/// The flyout panel's dedicated winit window + transparent presenter (macOS).
#[cfg(target_os = "macos")]
struct Flyout {
    focus_seen: bool,
    focus_pending: bool,
    accessibility: AccessibilityBridge,
    window: Rc<Window>,
    presenter: Option<super::mac_present::Presenter>,
    pm: tiny_skia::Pixmap,
    density: Density,
    w: u32,
    h: u32,
    cursor: PhysicalPosition<f64>,
    /// header-move drag (moves the window) / grip-resize drag (resizes the card)
    move_drag: bool,
    resize_drag: bool,
    drag_screen: (f64, f64),
}

/// Converts a `MouseScrollDelta` to a signed row count (positive = scroll down).
fn scroll_rows(delta: MouseScrollDelta) -> f32 {
    match delta {
        MouseScrollDelta::LineDelta(_, y) => y,
        MouseScrollDelta::PixelDelta(p) => p.y as f32,
    }
}

/// Screen-space cursor: `window.outer_position() + local`.
fn window_screen_cursor(window: &Window, local: PhysicalPosition<f64>) -> (f64, f64) {
    let base = window
        .outer_position()
        .map(|p| (p.x as f64, p.y as f64))
        .unwrap_or((0.0, 0.0));
    (base.0 + local.x, base.1 + local.y)
}

/// The full rect (not the taskbar-excluded work area) of the monitor `window`
/// currently sits on, in screen pixels.
fn monitor_rect(window: &Window) -> Option<Rect> {
    let mon = window.current_monitor()?;
    let mp = mon.position();
    let ms = mon.size();
    Some(Rect {
        x: mp.x as f32,
        y: mp.y as f32,
        w: ms.width as f32,
        h: ms.height as f32,
    })
}

/// Screen rect of a panel card whose window sits at `(origin_x, origin_y)`.
fn card_rect(origin_x: f32, origin_y: f32, l: &panel::Layout, density: Density) -> Rect {
    density.screen_rect((origin_x, origin_y), Rect {
        x: l.card_x,
        y: l.card_y,
        w: l.card_w,
        h: l.card_h,
    })
}

impl PortableApp {
    fn run_accessibility(&mut self, command: AccessibilityCommand, flyout: bool) {
        let pick = self.pet.apply_accessibility_command(command);
        #[cfg(target_os = "macos")]
        if flyout {
            self.after_flyout_action(pick);
        } else if let Some(pick) = pick {
            self.set_clipboard(pick);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = flyout;
            if let Some(pick) = pick {
                self.set_clipboard(pick);
            }
        }
        self.apply_size();
        if let Some(window) = &self.window {
            window.request_redraw();
        }
        #[cfg(target_os = "macos")]
        if let Some(f) = &self.flyout {
            f.window.request_redraw();
        }
    }
    fn accessibility_editor_focused(&mut self, flyout: bool) -> bool {
        #[cfg(target_os = "macos")]
        let bridge = if flyout {
            self.flyout.as_mut().map(|f| &mut f.accessibility)
        } else {
            self.accessibility.as_mut()
        };
        #[cfg(not(target_os = "macos"))]
        let bridge = {
            let _ = flyout;
            self.accessibility.as_mut()
        };
        bridge.is_some_and(|bridge| bridge.model.editor_focused(&self.pet, bridge.surface))
    }
    fn accessibility_key(&mut self, event: &winit::event::KeyEvent, flyout: bool) -> bool {
        #[cfg(target_os = "macos")]
        let bridge = if flyout {
            self.flyout.as_mut().map(|f| &mut f.accessibility)
        } else {
            self.accessibility.as_mut()
        };
        #[cfg(not(target_os = "macos"))]
        let bridge = self.accessibility.as_mut();
        let Some(bridge) = bridge else {
            return false;
        };
        let (handled, command) = bridge.key(&self.pet, event, self.mods);
        if let Some(command) = command {
            self.run_accessibility(command, flyout);
        } else if handled {
            if let Some(window) = &self.window {
                window.request_redraw();
            }
        }
        handled
    }
    fn accessibility_text(&mut self, text: &str, flyout: bool) -> bool {
        #[cfg(target_os = "macos")]
        let bridge = if flyout {
            self.flyout.as_mut().map(|f| &mut f.accessibility)
        } else {
            self.accessibility.as_mut()
        };
        #[cfg(not(target_os = "macos"))]
        let bridge = self.accessibility.as_mut();
        let Some(bridge) = bridge else {
            return false;
        };
        let (handled, command) = bridge.text(&self.pet, text);
        if let Some(command) = command {
            self.run_accessibility(command, flyout);
        }
        handled
    }
    fn update_accessibility(&mut self) {
        // Drain bounded queues on the UI thread, keeping clipboard output on
        // the same reviewed path as mouse and keyboard history selections.
        for _ in 0..32 {
            let command = self
                .accessibility
                .as_mut()
                .and_then(|a| a.command(&self.pet));
            let Some(command) = command else {
                break;
            };
            let Some(command) = command else {continue;};
            if matches!(
                command,
                AccessibilityCommand::Focus
                    | AccessibilityCommand::SelectClip(_)
                    | AccessibilityCommand::SelectQueue(_)
                    | AccessibilityCommand::BeginSearch
                    | AccessibilityCommand::BeginTags(_)
            ) {
                if let Some(window) = &self.window {
                    window.focus_window();
                }
            }
            self.run_accessibility(command, false);
        }
        #[cfg(target_os = "macos")]
        for _ in 0..32 {
            let command = self
                .flyout
                .as_mut()
                .and_then(|f| f.accessibility.command(&self.pet));
            let Some(command) = command else {
                break;
            };
            let Some(command) = command else {continue;};
            if matches!(
                command,
                AccessibilityCommand::Focus
                    | AccessibilityCommand::SelectClip(_)
                    | AccessibilityCommand::SelectQueue(_)
                    | AccessibilityCommand::BeginSearch
                    | AccessibilityCommand::BeginTags(_)
            ) {
                if let Some(f) = &self.flyout {
                    f.window.focus_window();
                }
            }
            self.run_accessibility(command, true);
        }
        if let Some(a) = self.accessibility.as_mut() {
            a.update(&self.pet);
        }
        #[cfg(target_os = "macos")]
        if let Some(f) = self.flyout.as_mut() {
            f.accessibility.update(&self.pet);
        }
    }
    fn new(
        pet: Pet,
        clip_rx: Receiver<ClipCapture>,
        suppress: Suppress,
        hotkey: RegisteredHotkey,
        hotkey_label: String,
    ) -> Self {
        let (w, h) = pet.canvas_size();
        PortableApp {
            pet,
            window: None,
            accessibility: None,
            #[cfg(not(target_os = "macos"))]
            _context: None,
            #[cfg(not(target_os = "macos"))]
            surface: None,
            #[cfg(target_os = "macos")]
            presenter: None,
            pm: tiny_skia::Pixmap::new(w as u32, h as u32).unwrap(),
            density: Density::new(1.0),
            w: w as u32,
            h: h as u32,
            last_frame: Instant::now(),
            clip_rx,
            #[cfg(not(target_os = "macos"))]
            privacy_source: None,
            suppress,
            hotkey,
            hotkey_label,
            queue_active: None,
            #[cfg(not(target_os = "macos"))]
            staged_plain: None,
            cursor: PhysicalPosition::new(0.0, 0.0),
            mouse_down: false,
            dragging: false,
            panel_dragging: false,
            cat_drag: false,
            drag_screen: (0.0, 0.0),
            press_pos: PhysicalPosition::new(0.0, 0.0),
            mods: ModifiersState::default(),
            #[cfg(target_os = "macos")]
            flyout: None,
            #[cfg(target_os = "macos")]
            paste_target: None,
            #[cfg(target_os = "macos")]
            last_external_pid: None,
            #[cfg(target_os = "macos")]
            pending_paste: None,
        }
    }

    /// Resizes the window/buffers to the wanted size (scale or panel layout
    /// changed), shifted by `Pet::take_window_shift` so the cat stays put
    /// on screen, then repaints.
    fn apply_size(&mut self) {
        #[cfg(target_os = "macos")]
        self.reconcile_flyout();
        let Some(window) = self.window.clone() else {
            return;
        };
        let fit = self.pet.take_fit_panel();
        let (nw, nh) = self.density.physical_size(self.pet.canvas_size());

        let shift = self.pet.take_window_shift();
        let (dx, dy) = self.density.physical_shift(shift);
        if (dx, dy) != (0, 0) {
            if let Ok(pos) = window.outer_position() {
                window.set_outer_position(PhysicalPosition::new(pos.x + dx, pos.y + dy));
            }
        }
        // recreate buffers only when the size really changed — a pure card
        // move repaints in place
        if (nw, nh) != (self.w, self.h) {
            let _ = window.request_inner_size(PhysicalSize::new(nw, nh));
            self.w = nw;
            self.h = nh;
            self.pm = tiny_skia::Pixmap::new(nw, nh).unwrap();
            self.resize_surface();
        }
        self.paint();

        // The panel just opened: if the card landed off the monitor (the pet
        // sits near an edge, or a persisted offset put it offscreen), slide
        // the card — not the cat — back into view and re-apply once. `fit` is
        // already drained, so the recursive call can't loop.
        if fit && self.pet.embedded_panel_open() {
            if let Some((sdx, sdy)) = self.panel_fit_shift(&window) {
                self.pet.shift_panel(sdx, sdy);
                self.apply_size();
            }
        }
    }

    /// Canvas-unit shift that brings the open panel card fully onto the
    /// monitor it sits on, or None when it already fits. winit exposes the
    /// full monitor rect (not the taskbar-excluded work area), so the panel
    /// can still sit under a taskbar — acceptable; the win is keeping it on
    /// the screen at all.
    fn panel_fit_shift(&self, window: &Window) -> Option<(f32, f32)> {
        let win = window.outer_position().ok()?;
        // Monitor fit runs in physical screen pixels; return logical core units.
        let l = self.pet.panel.layout();
        let card = card_rect(win.x as f32, win.y as f32, &l, self.density);
        let vis = monitor_rect(window)?;
        let (dx, dy) = fit_delta(card, vis);
        (dx.abs() >= 0.5 || dy.abs() >= 0.5)
            .then_some(self.density.logical((dx as f64, dy as f64)))
    }

    /// Cursor position in screen coordinates (window position + local
    /// cursor); window-local coordinates would feed back into themselves
    /// while a panel drag moves/resizes the window under the pointer.
    fn screen_cursor(&self) -> (f64, f64) {
        match self.window.as_ref() {
            Some(w) => window_screen_cursor(w, self.cursor),
            None => (0.0, 0.0),
        }
    }

    /// Resizes the presentation buffers to the current `w`×`h`. On macOS the
    /// view's backing layer follows the window automatically, so this is a
    /// no-op there (the next `paint` pushes a correctly sized image).
    #[cfg(not(target_os = "macos"))]
    fn resize_surface(&mut self) {
        if let (Some(surface), Some(w), Some(h)) =
            (self.surface.as_mut(), NonZeroU32::new(self.w), NonZeroU32::new(self.h))
        {
            let _ = surface.resize(w, h);
        }
    }

    #[cfg(target_os = "macos")]
    fn resize_surface(&mut self) {}

    /// Renders the pet into the pixmap and presents it. macOS draws onto a
    /// transparent canvas and pushes it to the window's CALayer (a free-
    /// floating, background-transparent pet); every other platform draws the
    /// opaque "card" and blits it with softbuffer (ADR-0003 / LNR-0001).
    #[cfg(target_os = "macos")]
    fn paint(&mut self) {
        self.pet.render_at_density(&mut self.pm, self.density.scale());
        if let Some(a)=self.accessibility.as_mut(){a.draw_focus(&self.pet,&mut self.pm,self.density);}
        let scale = self.window.as_ref().map(|w| w.scale_factor()).unwrap_or(1.0);
        if let Some(presenter) = self.presenter.as_mut() {
            presenter.present(&self.pm, scale);
        }
    }

    #[cfg(not(target_os = "macos"))]
    fn paint(&mut self) {
        self.pet.render_card(&mut self.pm);
        if let Some(a)=self.accessibility.as_mut(){a.draw_focus(&self.pet,&mut self.pm,self.density);}
        let Some(surface) = self.surface.as_mut() else {
            return;
        };
        let Ok(mut buf) = surface.buffer_mut() else {
            return;
        };
        // tiny-skia premultiplied RGBA over an opaque card => straight RGB.
        let src = self.pm.data();
        for (dst, px) in buf.iter_mut().zip(src.chunks_exact(4)) {
            *dst = (px[0] as u32) << 16 | (px[1] as u32) << 8 | px[2] as u32;
        }
        let _ = buf.present();
    }

    /// Convert the raw physical cursor once at the logical core boundary.
    fn client_xy(&self) -> (f32, f32) {
        self.density.logical((self.cursor.x, self.cursor.y))
    }

    /// Clears the pending single/double-click state — used whenever a press
    /// is consumed by something other than the click/petting gesture.
    fn reset_click_state(&mut self) {
        self.mouse_down = false;
        self.pet.cancel_cat_press();
    }

    fn save_position(&mut self) {
        if let Some(window) = &self.window {
            if let Ok(pos) = window.outer_position() {
                self.pet.save_pos(pos.x, pos.y);
                return;
            }
        }
        self.pet.save();
    }

    /// Applies the persisted window level: 0 = always on top, 1 = normal (can
    /// go behind other windows), 2 = hidden (restored from the tray on macOS
    /// or the global panel hotkey). Surfaced via the menu on macOS only.
    fn apply_window_level(&self) {
        let Some(window) = &self.window else {
            return;
        };
        match self.pet.window_level() {
            2 => window.set_visible(false),
            level => {
                window.set_visible(true);
                window.set_window_level(if level == 0 {
                    WindowLevel::AlwaysOnTop
                } else {
                    WindowLevel::Normal
                });
            }
        }
    }

    /// Brings the (possibly obscured or hidden) window to the front and gives
    /// it focus — the panel hotkey's "reveal" for the embedded panel. On macOS
    /// the hotkey opens the caret-anchored flyout instead (its own window), so
    /// this is only used on Linux/Windows-portable.
    #[cfg(not(target_os = "macos"))]
    fn reveal(&mut self) {
        if self.pet.show_window() {
            self.apply_window_level(); // was hidden -> show
        }
        if let Some(window) = &self.window {
            window.focus_window();
        }
    }

    /// Write the selected clip, suppress our own capture once, then schedule
    /// macOS paste after the original app regains focus on the main run loop.
    fn set_clipboard(&mut self, pick: ClipPick) {
        #[cfg(target_os = "macos")]
        if self.pending_paste.take().is_some_and(|p| p.3) {
            self.pet.finish_queue_pick(false);
        }
        let queued = pick.queued;
        if queued && pick.image.is_some() {
            self.pet.finish_queue_pick(false);
            self.pet.queue_message(crate::i18n::QueueText::ImageUnsupported);
            return;
        }
        if queued && !self.pet.queue_output_valid() {
            self.pet.finish_queue_pick(false);
            return;
        }
        #[cfg(not(target_os = "macos"))]
        if queued && self.window.as_ref().is_some_and(|w| w.has_focus()) {
            self.staged_plain = Some(pick.plain_only);
            self.pet.panel.queue_target_pending = true;
            self.pet.queue_message(crate::i18n::QueueText::Target);
            return;
        }
        let sent = self.write_and_paste(pick);
        if queued {
            #[cfg(not(target_os = "macos"))]
            finish_queue_attempt(&mut self.pet, &mut self.staged_plain, sent);
            #[cfg(target_os = "macos")]
            if !sent { self.pet.finish_queue_pick(false); }
        }
    }

    #[cfg(target_os = "linux")]
    fn external_target(&self) -> Option<u32> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let window = self.window.as_ref()?.window_handle().ok()?;
        let own = match window.as_raw() {
            RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok()?,
            RawWindowHandle::Xcb(handle) => handle.window.get(),
            _ => return None,
        };
        super::linux_clipboard::external_focus(own)
    }

    #[cfg(windows)]
    fn external_target(&self) -> Option<super::win_focus::PasteTarget> {
        super::win_focus::PasteTarget::external()
    }

    fn write_and_paste(&mut self, pick: ClipPick) -> bool {
        #[cfg(any(target_os = "macos", windows))]
        let written_generation;
        #[cfg(target_os = "linux")]
        let written_selection;
        #[cfg(not(target_os = "macos"))]
        let destination = if pick.queued {
            let Some(target) = self.external_target() else { return false; };
            Some(target)
        } else { None };
        if pick.image.is_some() {
            return false;
        } // Image clipboard is Windows-native only.
        {
            // Publish the identity before the watcher can accept the write.
            let mut marker = self.suppress.lock().unwrap_or_else(|e| e.into_inner());
            #[cfg(target_os = "macos")]
            {
                let formats = if pick.plain_only {
                    None
                } else {
                    pick.formats.as_ref()
                };
                let Some((generation, complete)) = super::mac_clipboard::write(&pick.text, formats)
                else {
                    return false;
                };
                written_generation = generation;
                *marker = Some(generation);
                if pick.queued && !complete {
                    return false;
                }
            }
            #[cfg(windows)]
            {
                let formats = if pick.plain_only {
                    None
                } else {
                    pick.formats.as_ref()
                };
                let Some(generation) = self.window.as_ref()
                    .and_then(|w| super::win_privacy::write_window_text(w, &pick.text, formats))
                    .and_then(|write| write.acknowledge(&mut marker, pick.queued))
                else {
                    return false;
                };
                written_generation = generation as isize;
            }
            #[cfg(target_os = "linux")]
            {
                if pick.queued
                    && !pick.plain_only
                    && pick.formats.as_ref().is_some_and(|f| !f.is_empty())
                {
                    return false;
                }
                let Ok(mut clipboard) = arboard::Clipboard::new() else {
                    return false;
                };
                if clipboard.set_text(pick.text.clone()).is_err() {
                    return false;
                }
                let probe = super::linux_clipboard::SourceProbe::open();
                let owner = probe.as_ref().and_then(|p| p.own_selection());
                *marker = owner.map(|id| id as isize);
                written_selection = (probe, owner);
            }
        }
        if pick.paste {
            #[cfg(target_os = "macos")]
            {
                if !super::mac_paste::trusted() {
                    use crate::i18n::{t, Msg};
                    super::mac_dialogs::info(
                        t(self.pet.lang(), Msg::PastePermissionTitle),
                        t(self.pet.lang(), Msg::PastePermissionBody),
                    );
                    return false;
                }
                // The flyout owns its captured target. Embedded panels use
                // the most recent external app, observed before cat focus.
                let target = self.paste_target.or(self.last_external_pid);
                if let Some(pid) = target {
                    if super::mac_paste::activate(pid) {
                        let now = Instant::now();
                        self.pending_paste = Some((
                            pid,
                            now + Duration::from_millis(100),
                            now + Duration::from_secs(1),
                            pick.queued,
                            written_generation,
                        ));
                        return true;
                    }
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                let ready = !pick.queued || destination == self.external_target();
                #[cfg(windows)]
                let ready = ready && written_generation == super::win_privacy::generation();
                #[cfg(windows)]
                let sent = ready && paste_synthesize();
                #[cfg(target_os = "linux")]
                let sent = ready && if pick.queued {
                    let (probe, owner) = written_selection;
                    probe.is_some_and(|p| p.dispatch_if_owner(owner, paste_synthesize))
                } else { paste_synthesize() };
                return sent;
            }
        }
        !pick.paste
    }

    /// Replaces the OS registration and labels only the chord that succeeded.
    fn apply_new_hotkey(&mut self, spec: &str) {
        let mut registration = Registration::default();
        registration.rebind(spec, |hk| self.hotkey.bind(hk));
        self.hotkey_label = registration.label();
        self.pet.set_panel_hint(if self.hotkey_label.is_empty() { "C".into() }
            else { format!("{} / C", self.hotkey_label) });
        if self.hotkey_label.is_empty() { self.pet.notify_hotkey_failed(); }
        else if registration.fallback() {
            self.pet.notify_hotkey_fallback(&Hotkey::from_spec(spec).display(), &self.hotkey_label);
        }
    }

    /// Cycles the panel hotkey to the next preset (the `K` shortcut / Windows
    /// tray parity): advances the persisted spec in the core, then re-registers.
    fn cycle_hotkey(&mut self) {
        let spec = self.pet.cycle_hotkey();
        self.apply_new_hotkey(&spec);
    }

    /// macOS right-click: build the platform-agnostic menu model, render it as
    /// a native NSMenu, and apply the chosen action. State changes happen in
    /// `Pet::apply_menu_action`; the outcomes that need OS work (
    /// About dialog, autostart, update page, quit) are finished here.
    #[cfg(target_os = "macos")]
    fn show_context_menu(&mut self, event_loop: &ActiveEventLoop) {
        use crate::i18n::{about_text, t, Msg};
        use crate::menu::MenuOutcome;

        let Some(window) = self.window.clone() else {
            return;
        };
        let autostart = super::mac_autostart::is_enabled();
        let entries = self.pet.build_menu(&self.hotkey_label, autostart);
        let Some(action) = super::mac_menu::popup(&window, &entries) else {
            return;
        };
        let lang = self.pet.lang();
        match self.pet.apply_menu_action(action) {
            MenuOutcome::Handled => {}
            MenuOutcome::Quit => {
                self.save_position();
                event_loop.exit();
            }
            MenuOutcome::ShowAbout => {
                let body = about_text(
                    lang,
                    env!("CARGO_PKG_VERSION"),
                    &self.hotkey_label,
                    self.pet.clips.len(),
                );
                super::mac_dialogs::info(t(lang, Msg::MenuAbout), &body);
            }
            MenuOutcome::ToggleAutostart => {
                super::mac_autostart::set(!autostart);
            }
            MenuOutcome::ReregisterHotkey(spec) => self.apply_new_hotkey(&spec),
            MenuOutcome::ApplyWindowLevel => self.apply_window_level(),
            MenuOutcome::OpenGithub => crate::update::open_github(),
            MenuOutcome::InstallUpdate => self.install_update(),
        }
    }

    fn install_update(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some(version) = self.pet.update_available().map(str::to_owned) {
            crate::update::begin_install(&version);
            self.pet.notify_update_downloading();
        }
        #[cfg(not(target_os = "macos"))]
        crate::update::open_releases_page();
    }

    /// Applies a keyboard shortcut (panel closed).
    fn shortcut(&mut self, code: KeyCode, event_loop: &ActiveEventLoop) {
        match code {
            KeyCode::KeyS => {
                self.pet
                    .set_scale_idx((self.pet.st.scale_idx + 1) % 3);
            }
            KeyCode::KeyA => self.pet.open_cat_picker(),
            KeyCode::KeyM => {
                self.pet.st.sound_mode = (self.pet.st.sound_mode + 1) % 2;
                self.pet.dirty = true;
            }
            KeyCode::KeyL => {
                self.pet.st.locked = !self.pet.st.locked;
                self.pet.dirty = true;
            }
            KeyCode::KeyG => {
                let lang = self.pet.lang().toggled();
                self.pet.st.set_lang(lang);
                self.pet.dirty = true;
            }
            KeyCode::KeyC => self.pet.toggle_panel(),
            KeyCode::KeyK => self.cycle_hotkey(),
            #[cfg(not(target_os = "macos"))]
            KeyCode::KeyR => {
                let days = match self.pet.st.retention_days { 0 => 1, 1 => 7, 7 => 30, _ => 0 };
                self.pet.apply_menu_action(crate::menu::MenuAction::SetRetention(days));
            }
            #[cfg(not(target_os = "macos"))]
            KeyCode::BracketRight => {
                let sources = self.pet.privacy_sources();
                if !sources.is_empty() {
                    let index = self.privacy_source.as_ref().and_then(|n| sources.iter().position(|s| s == n))
                        .map_or(0, |i| (i + 1) % sources.len());
                    let name = &sources[index];
                    self.pet.set_toast(crate::i18n::source_status(self.pet.lang(), name, self.pet.st.excludes(name)), 3.0);
                    self.privacy_source = Some(name.clone());
                }
            }
            #[cfg(not(target_os = "macos"))]
            KeyCode::KeyE => {
                if let Some(name) = &self.privacy_source {
                    self.pet.apply_menu_action(crate::menu::MenuAction::ToggleExcludedSource(name.clone()));
                }
            }
            KeyCode::KeyO => self.pet.toggle_panel_autoclose(),
            KeyCode::KeyV => self.pet.toggle_panel_view(),
            KeyCode::KeyU => {
                // only meaningful once the update toast announced a version
                if self.pet.update_available().is_some() {
                    self.install_update();
                }
            }
            KeyCode::KeyQ | KeyCode::Escape => {
                self.save_position();
                event_loop.exit();
            }
            _ => {}
        }
    }

    /// Keyboard input while the panel is open: search + navigation.
    fn panel_key(&mut self, event: &winit::event::KeyEvent) {
        if self.accessibility_key(event,false){return;}
        // Ctrl on Linux/Windows-portable, Cmd on macOS — accept either
        let ctrl = self.mods.control_key() || self.mods.super_key();
        if self.paste_workbench_editor(event, ctrl) {
            return;
        }
        if let Some(key) = nav_from_key(event, ctrl, self.mods.shift_key(), self.mods.alt_key()) {
            if let Some(pick) = self.pet.panel_nav(key) {
                self.set_clipboard(pick);
            }
            return;
        }
        self.forward_text_input(event, ctrl);
    }

    /// Clipboard reads are explicit and scoped to the visible text editor.
    fn paste_workbench_editor(&mut self, event: &winit::event::KeyEvent, ctrl: bool) -> bool {
        let flyout=self.pet.flyout_open();
        let accessible=self.accessibility_editor_focused(flyout);
        if !ctrl
            || event.physical_key != PhysicalKey::Code(KeyCode::KeyV)
            || (!self.pet.panel_editor_accepts_paste()&&!accessible)
        {
            return false;
        }
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            if let Ok(text) = clipboard.get_text() {
                if !self.accessibility_text(&text,flyout){self.pet.panel_editor_paste(&text);}
            }
        }
        true
    }

    /// Forwards printable characters to the panel search box, skipping
    /// unhandled ctrl/cmd chords.
    fn forward_text_input(&mut self, event: &winit::event::KeyEvent, ctrl: bool) {
        if ctrl {
            return;
        }
        if let Some(txt) = &event.text {
            let flyout=self.pet.flyout_open();
            if self.accessibility_text(txt,flyout){return;}
            for c in txt.chars() {
                self.pet.panel_char(c);
            }
        }
    }
}

// ---- caret-anchored flyout (macOS only) ------------------------------------

#[cfg(target_os = "macos")]
impl PortableApp {
    fn flyout_id(&self) -> Option<WindowId> {
        self.flyout.as_ref().map(|f| f.window.id())
    }

    /// Opens the panel as a flyout at the text caret (else the mouse cursor),
    /// creating its window on first use, sizing it to the card and focusing it
    /// for the search box. The cat window is left untouched.
    fn open_flyout(&mut self, event_loop: &ActiveEventLoop) {
        // Capture before creating/showing either ClipCat window; repeated
        // hotkeys while we own focus must not replace the external target.
        if let Some(pid) = super::mac_paste::frontmost_pid() {
            if pid != std::process::id() as i32 { self.paste_target = Some(pid); }
        }
        if self.pending_paste.take().is_some_and(|p| p.3) { self.pet.finish_queue_pick(false); }
        self.pet.open_flyout();
        let (fw, fh) = self.pet.flyout_size();
        let (fw, fh) = (fw as u32, fh as u32);

        if self.flyout.is_none() {
            let attrs = Window::default_attributes()
                .with_title("ClipCat Clipboard")
                .with_inner_size(LogicalSize::new(fw, fh))
                .with_decorations(false)
                .with_transparent(true)
                .with_resizable(false)
                .with_window_level(WindowLevel::AlwaysOnTop)
                .with_visible(false);
            let Ok(win) = event_loop.create_window(attrs) else {
                return;
            };
            let win = Rc::new(win);
            let accessibility=AccessibilityBridge::new(event_loop,&win,AccessibilitySurface::Flyout);
            win.set_ime_allowed(true);
            let presenter = super::mac_present::Presenter::new(&win);
            self.flyout = Some(Flyout {
                accessibility,
                focus_seen: false,
                focus_pending: true,
                window: win,
                presenter,
                pm: tiny_skia::Pixmap::new(fw, fh).unwrap(),
                density: Density::new(1.0),
                w: fw,
                h: fh,
                cursor: PhysicalPosition::new(0.0, 0.0),
                move_drag: false,
                resize_drag: false,
                drag_screen: (0.0, 0.0),
            });
        }
        self.place_flyout(super::mac_caret::caret_screen_pos());
        if let Some(f) = self.flyout.as_mut() {
            f.focus_seen = false;
            f.focus_pending = true;
            f.window.set_visible(true);
        }
        self.paint_flyout();
    }

    /// Rebuilds the flyout window/buffers to the current [`Pet::flyout_size`]
    /// (after a grip-resize or before opening). No-op when unchanged.
    fn resize_flyout_buffers(&mut self) {
        let (fw, fh) = self.pet.flyout_size();
        let (fw, fh) = (fw as u32, fh as u32);
        if let Some(f) = self.flyout.as_mut() {
            let (fw, fh) = f.density.physical_size((fw as i32, fh as i32));
            if (fw, fh) != (f.w, f.h) {
                let _ = f.window.request_inner_size(PhysicalSize::new(fw, fh));
                f.w = fw;
                f.h = fh;
                f.pm = tiny_skia::Pixmap::new(fw, fh).unwrap();
            }
        }
    }

    /// Positions the flyout window so its card lands at `anchor` (physical px,
    /// top-left), slid onto the monitor it falls on. Falls back near the
    /// top-left when no anchor is available.
    fn place_flyout(&mut self, anchor: Option<(f64, f64)>) {
        let l = self.pet.panel.layout_standalone();
        let Some(f) = self.flyout.as_mut() else {
            return;
        };
        let (ax, ay) = anchor.unwrap_or((40.0, 40.0));
        // window top-left so the card (at card_x/card_y inside it) hits anchor
        let mut wx = ax;
        let mut wy = ay;
        // park there first so current_monitor resolves the anchor's monitor
        f.window
            .set_outer_position(PhysicalPosition::new(wx as i32, wy as i32));
        f.density = Density::new(f.window.current_monitor()
            .map(|m| m.scale_factor()).unwrap_or_else(|| f.window.scale_factor()));
        wx -= l.card_x as f64 * f.density.scale() as f64;
        wy -= l.card_y as f64 * f.density.scale() as f64;
        if let Some(vis) = monitor_rect(&f.window) {
            let card = card_rect(wx as f32, wy as f32, &l, f.density);
            let (dx, dy) = fit_delta(card, vis);
            wx += dx as f64;
            wy += dy as f64;
        }
        f.window
            .set_outer_position(PhysicalPosition::new(wx as i32, wy as i32));
        self.resize_flyout_buffers();
    }

    fn paint_flyout(&mut self) {
        let Some(f) = self.flyout.as_mut() else {
            return;
        };
        self.pet.render_flyout_at_density(&mut f.pm, f.density.scale());
        f.accessibility.draw_focus(&self.pet,&mut f.pm,f.density);
        let scale = f.window.scale_factor();
        if let Some(p) = f.presenter.as_mut() {
            p.present(&f.pm, scale);
        }
    }

    /// Retire an unowned surface before cat layout/focus or queued flyout input.
    fn reconcile_flyout(&mut self) -> bool {
        if !self.pet.flyout_open() { self.paste_target = None; }
        super::flyout::dispatch(self.pet.flyout_open(), || {
            if let Some(f) = self.flyout.as_mut() {
                f.move_drag = false;
                f.resize_drag = false;
                if f.window.is_visible().unwrap_or(false) { f.window.set_visible(false); }
            }
        }, || ()).is_some()
    }

    fn close_flyout(&mut self) {
        self.paste_target = None;
        if self.pet.flyout_open() { self.pet.close_flyout(); }
        if let Some(f) = self.flyout.as_ref() {
            f.window.set_visible(false);
        }
    }

    /// Screen cursor for a flyout drag (window origin + local cursor); the
    /// window moves/resizes under the pointer, so window-local deltas would
    /// feed back into themselves.
    fn flyout_screen_cursor(&self) -> (f64, f64) {
        let Some(f) = self.flyout.as_ref() else {
            return (0.0, 0.0);
        };
        window_screen_cursor(&f.window, f.cursor)
    }

    fn flyout_window_event(&mut self, event: WindowEvent) {
        if !self.reconcile_flyout() { return; }
        match event {
            WindowEvent::RedrawRequested => self.paint_flyout(),
            WindowEvent::ScaleFactorChanged { scale_factor, mut inner_size_writer } => {
                if let Some(f) = self.flyout.as_mut() {
                    f.density = Density::new(scale_factor);
                    let (w, h) = f.density.physical_size(self.pet.flyout_size());
                    let _ = inner_size_writer.request_inner_size(PhysicalSize::new(w, h));
                    f.move_drag = false;
                    f.resize_drag = false;
                }
                self.pet.panel_drag_end();
                self.pet.clear_cursor();
                self.resize_flyout_buffers();
                if let Some(f) = self.flyout.as_ref() {
                    if let (Ok(pos), Some(vis)) = (f.window.outer_position(), monitor_rect(&f.window)) {
                        let l = self.pet.panel.layout_standalone();
                        let card = card_rect(pos.x as f32, pos.y as f32, &l, f.density);
                        let (dx, dy) = fit_delta(card, vis);
                        f.window.set_outer_position(PhysicalPosition::new(
                            pos.x + dx.round() as i32, pos.y + dy.round() as i32));
                    }
                }
                self.paint_flyout();
            }
            WindowEvent::Focused(true) => {
                if let Some(f) = self.flyout.as_mut() { f.focus_seen = true; }
            }
            WindowEvent::Focused(false) => {
                if self.flyout.as_ref().is_some_and(|f|
                    super::flyout::dismiss_on_focus_loss(f.focus_seen, f.window.has_focus())) {
                    self.close_flyout();
                }
            }
            WindowEvent::CloseRequested => self.close_flyout(),
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(f) = self.flyout.as_mut() {
                    f.cursor = position;
                }
                let density = self.flyout.as_ref().map(|f| f.density).unwrap_or(Density::new(1.0));
                let (cx, cy) = density.logical((position.x, position.y));
                self.pet.set_cursor(cx, cy);
                let (mv, rz) = self
                    .flyout
                    .as_ref()
                    .map(|f| (f.move_drag, f.resize_drag))
                    .unwrap_or((false, false));
                if mv || rz {
                    let sc = self.flyout_screen_cursor();
                    let ds = self.flyout.as_ref().map(|f| f.drag_screen).unwrap();
                    let (dx, dy) = (sc.0 - ds.0, sc.1 - ds.1);
                    if dx != 0.0 || dy != 0.0 {
                        if mv {
                            if let Some(f) = self.flyout.as_ref() {
                                if let Ok(p) = f.window.outer_position() {
                                    f.window.set_outer_position(PhysicalPosition::new(
                                        p.x + dx as i32,
                                        p.y + dy as i32,
                                    ));
                                }
                            }
                        } else {
                            let (dx, dy) = density.logical((dx, dy));
                            self.pet.panel_drag_update(dx, dy);
                        }
                        if let Some(f) = self.flyout.as_mut() {
                            f.drag_screen = sc;
                        }
                    }
                }
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => {
                    let (cx, cy) = self
                        .flyout
                        .as_ref()
                        .map(|f| f.density.logical((f.cursor.x, f.cursor.y)))
                        .unwrap_or((0.0, 0.0));
                    if let Some(f)=self.flyout.as_mut(){f.accessibility.model.pointer_focus(&self.pet,AccessibilitySurface::Flyout,cx as f64,cy as f64);}
                    if self.pet.panel_drag_start(cx, cy) {
                        let kind = self.pet.panel_drag_kind();
                        let sc = self.flyout_screen_cursor();
                        if let Some(f) = self.flyout.as_mut() {
                            f.drag_screen = sc;
                            match kind {
                                Some(crate::panel::PanelDrag::Move) => f.move_drag = true,
                                Some(crate::panel::PanelDrag::Resize) => f.resize_drag = true,
                                None => {}
                            }
                        }
                        return;
                    }
                    if self.pet.panel_hit(cx, cy) {
                        let pick = self.pet.panel_click(cx, cy);
                        self.after_flyout_action(pick);
                    }
                }
                ElementState::Released => {
                    let dragging = self
                        .flyout
                        .as_ref()
                        .map(|f| f.move_drag || f.resize_drag)
                        .unwrap_or(false);
                    if dragging {
                        if let Some(f) = self.flyout.as_mut() {
                            f.move_drag = false;
                            f.resize_drag = false;
                        }
                        self.pet.panel_drag_end();
                    }
                }
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = scroll_rows(delta);
                if dy != 0.0 {
                    self.pet.panel_wheel(if dy < 0.0 { 1 } else { -1 });
                }
            }
            WindowEvent::Ime(Ime::Commit(s)) => {
                if self.accessibility_text(&s,true){return;}
                for c in s.chars() {
                    self.pet.panel_char(c);
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                // Focus-state synchronization describes already-held keys,
                // rather than a new text or command action in this surface.
                if event.state == ElementState::Pressed && !is_synthetic {
                    self.flyout_key(&event);
                }
            }
            _ => {}
        }
    }

    /// Like [`panel_key`](Self::panel_key), but reconciles the flyout window
    /// (hide on dismiss, paste on pick) after each navigation key.
    fn flyout_key(&mut self, event: &winit::event::KeyEvent) {
        if self.accessibility_key(event,true){return;}
        let ctrl = self.mods.control_key() || self.mods.super_key();
        if self.paste_workbench_editor(event, ctrl) {
            return;
        }
        if let Some(key) = nav_from_key(event, ctrl, self.mods.shift_key(), self.mods.alt_key()) {
            let pick = self.pet.panel_nav(key);
            self.after_flyout_action(pick);
            return;
        }
        self.forward_text_input(event, ctrl);
    }

    /// After a flyout click/key: hide the window if the panel closed (a pick
    /// with auto-close, or Esc), then hand any picked clip to the clipboard.
    fn after_flyout_action(&mut self, pick: Option<ClipPick>) {
        if !self.pet.flyout_open() {
            if let Some(f) = self.flyout.as_ref() {
                f.window.set_visible(false);
            }
        }
        if let Some(pick) = pick {
            self.set_clipboard(pick);
        }
        if !self.pet.flyout_open() { self.paste_target = None; }
    }
}

impl ApplicationHandler<HotkeyEvent> for PortableApp {
    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: HotkeyEvent) {
        self.update_accessibility();
        if matches!(event, HotkeyEvent::QueueNext) {
            #[cfg(target_os = "macos")]
            {
                let Some(pid) = super::mac_paste::frontmost_pid().filter(|id| *id != std::process::id() as i32) else { return; };
                self.paste_target = Some(pid);
            }
            if self.window.as_ref().is_some_and(|w| w.has_focus()) { return; }
            #[cfg(not(target_os = "macos"))]
            let pick = destination_queue_pick(&mut self.pet, &mut self.staged_plain);
            #[cfg(target_os = "macos")]
            let pick = self.pet.next_queue_pick();
            if let Some(pick) = pick { self.set_clipboard(pick); }
            return;
        }
        #[cfg(target_os = "macos")]
        self.open_flyout(event_loop);
        #[cfg(not(target_os = "macos"))]
        { let _ = event_loop; self.pet.open_panel(); self.reveal(); }
        self.apply_size();
        if let Some(window) = &self.window { window.request_redraw(); }
    }
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let (w, h) = self.pet.canvas_size();
        let initial_density = event_loop.primary_monitor()
            .map(|m| if cfg!(target_os = "macos") { m.scale_factor() } else { 1.0 }).unwrap_or(1.0);
        let (pw, ph) = Density::new(initial_density).physical_size((w, h));

        // initial position: saved, else bottom-right of the primary monitor
        let pos = if self.pet.st.has_pos {
            PhysicalPosition::new(self.pet.st.pos_x, self.pet.st.pos_y)
        } else {
            let (mw, mh) = event_loop
                .primary_monitor()
                .map(|m| (m.size().width as i32, m.size().height as i32))
                .unwrap_or((1920, 1080));
            PhysicalPosition::new(mw - pw as i32 - 40, mh - ph as i32 - 64)
        };

        // macOS presents through a non-opaque CALayer (transparent, floating
        // pet); softbuffer platforms keep the opaque card (ADR-0003).
        let transparent = cfg!(target_os = "macos");
        let attrs = Window::default_attributes()
            .with_title("ClipCat")
            .with_visible(false)
            .with_inner_size(PhysicalSize::new(w as u32, h as u32))
            .with_position(pos)
            .with_decorations(false)
            .with_transparent(transparent)
            .with_resizable(false)
            .with_window_level(WindowLevel::AlwaysOnTop);

        #[cfg(target_os = "macos")]
        let attrs = attrs.with_inner_size(LogicalSize::new(w, h));
        let window = match event_loop.create_window(attrs) {
            Ok(win) => Rc::new(win),
            Err(_) => {
                event_loop.exit();
                return;
            }
        };
        // Korean search input needs the IME (composition arrives as Ime::Commit)
        window.set_ime_allowed(true);
        self.accessibility=Some(AccessibilityBridge::new(event_loop,&window,AccessibilitySurface::Companion));

        #[cfg(not(target_os = "macos"))]
        {
            let context = softbuffer::Context::new(window.clone()).ok();
            let surface = context
                .as_ref()
                .and_then(|ctx| softbuffer::Surface::new(ctx, window.clone()).ok());
            self._context = context;
            self.surface = surface;
        }
        #[cfg(target_os = "macos")]
        {
            self.presenter = super::mac_present::Presenter::new(&window);
        }

        self.density = window_density(&window);
        self.window = Some(window);
        let (w, h) = self.density.physical_size(self.pet.canvas_size());
        self.w = w;
        self.h = h;
        self.pm = tiny_skia::Pixmap::new(w, h).unwrap();
        self.resize_surface();
        self.last_frame = Instant::now();
        self.paint();
        self.apply_window_level(); // enforce a persisted level/hide
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if let (Some(a),Some(window))=(self.accessibility.as_mut(),self.window.as_ref()) {
            if window.id()==id {a.adapter.process_event(window,&event);}
        }
        #[cfg(target_os = "macos")]
        if let Some(f)=self.flyout.as_mut(){if f.window.id()==id {f.accessibility.adapter.process_event(&f.window,&event);}}
        // An assistive selection request may precede a keyboard/IME/pointer
        // event in this event-loop batch. Apply it before interpreting input,
        // rather than leaving it pending until about_to_wait.
        if matches!(&event, WindowEvent::KeyboardInput { .. } | WindowEvent::Ime(_) | WindowEvent::MouseInput { .. }) {
            self.update_accessibility();
        }
        // the caret-anchored flyout (macOS) is a second window: route its
        // events to the flyout handler, leaving the cat window's path below.
        #[cfg(target_os = "macos")]
        if self.flyout_id() == Some(id) {
            self.flyout_window_event(event);
            return;
        }
        #[cfg(not(target_os = "macos"))]
        let _ = id;
        match event {
            WindowEvent::CloseRequested => {
                self.save_position();
                event_loop.exit();
            }
            WindowEvent::RedrawRequested => self.paint(),
            #[cfg(target_os = "macos")]
            WindowEvent::ScaleFactorChanged { scale_factor, mut inner_size_writer } => {
                self.density = Density::new(scale_factor);
                let (w, h) = self.density.physical_size(self.pet.canvas_size());
                let _ = inner_size_writer.request_inner_size(PhysicalSize::new(w, h));
                self.panel_dragging = false;
                self.cat_drag = false;
                self.reset_click_state();
                if self.pet.embedded_panel_open() {
                    self.pet.panel_drag_end();
                    self.pet.clear_cursor();
                }
                self.apply_size();
                if self.pet.embedded_panel_open() {
                    if let Some(window) = self.window.as_ref() {
                        if let Some((dx, dy)) = self.panel_fit_shift(window) {
                            self.pet.shift_panel(dx, dy);
                            self.apply_size();
                        }
                    }
                }
            }
            WindowEvent::Focused(false) => self.reset_click_state(),
            WindowEvent::CursorEntered { .. } => self.pet.set_hover(true),
            WindowEvent::CursorLeft { .. } => {
                self.pet.set_hover(false);
                self.pet.cancel_cat_press();
                self.pet.clear_cursor();
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.cursor = position;
                let (cx, cy) = self.client_xy();
                self.pet.set_cursor(cx, cy);
                self.pet.cat_motion(cx, cy);
                if self.panel_dragging || self.cat_drag {
                    // card drag / cat-body drag (mirror images of each other):
                    // Keep screen deltas raw until crossing into logical core units.
                    let sc = self.screen_cursor();
                    let (dx, dy) = (sc.0 - self.drag_screen.0, sc.1 - self.drag_screen.1);
                    if dx != 0.0 || dy != 0.0 {
                        let (dx, dy) = self.density.logical((dx, dy));
                        if self.panel_dragging {
                            self.pet.panel_drag_update(dx, dy);
                        } else {
                            self.pet.drag_pet(dx, dy);
                        }
                        self.drag_screen = sc;
                    }
                } else if self.mouse_down && !self.dragging && !self.pet.st.locked {
                    let (dx, dy) = self.density.logical((position.x - self.press_pos.x,
                        position.y - self.press_pos.y));
                    if dx * dx + dy * dy > 9.0 {
                        self.pet.cancel_cat_press();
                        self.dragging = true;
                        self.mouse_down = false;
                        if self.pet.embedded_panel_open() {
                            // keep the card fixed; move the cat incrementally
                            // (drag_window() is a one-shot whole-window move,
                            // which would drag the card along — not wanted here)
                            self.cat_drag = true;
                            self.drag_screen = self.screen_cursor();
                        } else if let Some(window) = &self.window {
                            let _ = window.drag_window();
                        }
                    }
                }
            }
            WindowEvent::MouseInput { state, button, .. } => match button {
                MouseButton::Left => match state {
                    ElementState::Pressed => {
                        self.pet.cancel_cat_press();
                        let (cx, cy) = self.client_xy();
                        if let Some(a)=self.accessibility.as_mut(){a.model.pointer_focus(&self.pet,AccessibilitySurface::Companion,cx as f64,cy as f64);}
                        if let Some(action) = self.pet.companion_action_at(cx, cy) {
                            self.pet.apply_menu_action(action);
                            self.reset_click_state();
                            return;
                        }
                        // header strip / resize grip start a card drag (the
                        // grip pokes slightly past the card edge)
                        if self.pet.embedded_panel_open() && self.pet.panel_drag_start(cx, cy) {
                            self.panel_dragging = true;
                            self.drag_screen = self.screen_cursor();
                            self.reset_click_state();
                            return;
                        }
                        if self.pet.embedded_panel_open() && self.pet.panel_hit(cx, cy) {
                            // panel interactions act on press; no drag/petting
                            if let Some(pick) = self.pet.panel_click(cx, cy) {
                                self.set_clipboard(pick);
                            }
                            self.reset_click_state();
                            return;
                        }
                        self.mouse_down = self.pet.cat_press(cx, cy);
                        self.dragging = false;
                        self.press_pos = self.cursor;
                    }
                    ElementState::Released => {
                        if self.panel_dragging {
                            self.panel_dragging = false;
                            self.pet.panel_drag_end();
                        } else if self.cat_drag {
                            self.cat_drag = false;
                        } else if self.mouse_down && !self.dragging {
                            let (cx, cy) = self.client_xy();
                            self.pet.cat_release(cx, cy);
                        }
                        self.mouse_down = false;
                        self.dragging = false;
                    }
                },
                MouseButton::Middle => {
                    // toggle on release to match the Windows native backend
                    // (WM_MBUTTONUP), keeping the panel-toggle timing in parity.
                    if state == ElementState::Released {
                        self.pet.toggle_panel();
                        #[cfg(target_os = "macos")]
                        if self.pet.embedded_panel_open() {
                            self.paste_target = None;
                            if let Some(pid) = super::mac_paste::frontmost_pid() {
                                if pid != std::process::id() as i32 { self.last_external_pid = Some(pid); }
                            }
                            if let Some(window) = &self.window { window.focus_window(); }
                        }
                    }
                }
                #[cfg(target_os = "macos")]
                MouseButton::Right => {
                    if state == ElementState::Pressed {
                        self.show_context_menu(event_loop);
                    }
                }
                _ => {}
            },
            WindowEvent::MouseWheel { delta, .. } => {
                let dy = scroll_rows(delta);
                let (cx, cy) = self.client_xy();
                // Local panel scrolling only.
                if self.pet.embedded_panel_open() && self.pet.panel_hit(cx, cy) && dy != 0.0 {
                    self.pet.panel_wheel(if dy < 0.0 { 1 } else { -1 });
                }
            }
            WindowEvent::Ime(Ime::Commit(s)) => {
                if self.pet.embedded_panel_open() {
                    if self.accessibility_text(&s,false){return;}
                    for c in s.chars() {
                        self.pet.panel_char(c);
                    }
                }
            }
            WindowEvent::ModifiersChanged(m) => self.mods = m.state(),
            WindowEvent::KeyboardInput { event, is_synthetic, .. } => {
                // Keep platform/AT preprocessing above, but do not interpret
                // winit's focus-state synchronization as new app input.
                if event.state == ElementState::Pressed && !is_synthetic {
                    if self.pet.embedded_panel_open() {
                        self.panel_key(&event);
                    } else if !self.accessibility_key(&event, false) {
                        if let PhysicalKey::Code(code) = event.physical_key {
                            if let Some(code) = local_command(code, self.mods, event.repeat) {
                                self.shortcut(code, event_loop);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        #[cfg(target_os = "macos")]
        self.reconcile_flyout();
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.update_accessibility();
        #[cfg(target_os = "macos")]
        if !self.pet.flyout_open() && !self.pet.embedded_panel_open() {
            // Only an app identity is queried: no window titles, input or
            // accessibility contents. Retain it before a middle-click gives
            // the cat keyboard focus, just as on the explicit hotkey path.
            if let Some(pid) = super::mac_paste::frontmost_pid() {
                if pid != std::process::id() as i32 { self.last_external_pid = Some(pid); }
            }
        }
        #[cfg(target_os = "macos")]
        if self.pet.flyout_open() {
            if let Some(f) = self.flyout.as_mut() {
                if std::mem::take(&mut f.focus_pending) { f.window.focus_window(); }
            }
        }
        #[cfg(target_os = "macos")]
        match crate::update::poll_install() {
            crate::update::Install::Ready => {
                self.save_position();
                if crate::update::restart() { event_loop.exit(); return; }
                self.pet.notify_update_failed();
            }
            crate::update::Install::Failed => self.pet.notify_update_failed(),
            _ => {}
        }
        let now = Instant::now();
        #[cfg(target_os = "macos")]
        if let Some((pid, due, deadline, queued, generation)) = self.pending_paste {
            if now >= deadline || (queued && (!self.pet.queue_output_valid() || generation != super::mac_clipboard::generation())) {
                self.pending_paste = None;
                if queued { self.pet.finish_queue_pick(false); }
            }
            else if now >= due && super::mac_paste::frontmost_pid() == Some(pid) {
                self.pending_paste = None;
                let sent = super::mac_paste::paste();
                if queued { self.pet.finish_queue_pick(sent); }
            }
        }
        let active = self.pet.panel.queue.next().is_some();
        #[cfg(not(target_os = "macos"))]
        let active = {
            if self.staged_plain.is_some() && !self.pet.queue_output_valid() {
                self.staged_plain = None;
                self.pet.panel.queue_target_pending = false;
                self.pet.finish_queue_pick(false);
            }
            active || self.staged_plain.is_some()
        };
        let active = active.then_some(self.pet.panel.queue_hotkey);
        if self.queue_active != active {
            self.queue_active = active;
            self.pet.panel.clear_queue_shortcut_conflict();
            if !self.hotkey.bind_queue(active.map(crate::hotkey::queue_hotkey)) && active.is_some() {
                self.pet.queue_shortcut_failed();
            }
        }
        if now.duration_since(self.last_frame) >= TICK {
            self.last_frame = now;
            // the daily release check found a newer version
            if let Some(v) = crate::update::take_found() {
                self.pet.notify_update(&v);
            }
            // copy events observed by the clipboard watcher
            while let Ok(cap) = self.clip_rx.try_recv() {
                cap.deliver(&mut self.pet);
            }
            let redraw = self.pet.advance();
            if self.pet.take_size_changed() {
                self.apply_size();
            }
            if self.pet.should_autosave() {
                self.save_position();
            }
            if redraw {
                if let Some(window) = &self.window {
                    window.request_redraw();
                }
            }
            // the caret-anchored flyout paints into its own window; a grip
            // resize rebuilds its buffers
            #[cfg(target_os = "macos")]
            if redraw && self.pet.flyout_open() {
                if self.pet.take_flyout_resized() {
                    self.resize_flyout_buffers();
                }
                if let Some(f) = self.flyout.as_ref() {
                    f.window.request_redraw();
                }
            }
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(self.last_frame + TICK));
    }
}

#[cfg(not(target_os = "macos"))]
fn destination_queue_pick(pet: &mut Pet, staged: &mut Option<bool>) -> Option<ClipPick> {
    if let Some(plain) = *staged { pet.staged_queue_pick(plain) } else { pet.next_queue_pick() }
}

#[cfg(not(target_os = "macos"))]
fn finish_queue_attempt(pet: &mut Pet, staged: &mut Option<bool>, sent: bool) {
    if !sent && staged.is_some() && pet.queue_output_valid() {
        // Keep the original replay/combine ticket, not merely the next queue row.
        pet.queue_message(crate::i18n::QueueText::Failed);
    } else {
        *staged = None;
        pet.finish_queue_pick(sent);
    }
    pet.panel.queue_target_pending = staged.is_some();
}

fn local_command(code: KeyCode, mods: ModifiersState, repeat: bool) -> Option<KeyCode> {
    (!repeat && mods.is_empty()).then_some(code)
}

/// Maps a winit key event (+ Ctrl/Cmd state) to a panel [`NavKey`]. Shared by
/// the embedded panel ([`PortableApp::panel_key`]) and the flyout window.
fn nav_from_key(event: &winit::event::KeyEvent, ctrl: bool, shift: bool, alt: bool) -> Option<NavKey> {
    nav_from_key_parts(event.physical_key, &event.logical_key, event.repeat, ctrl, shift, alt)
}

fn nav_from_key_parts(physical: PhysicalKey, logical: &winit::keyboard::Key, repeat: bool,
    ctrl: bool, shift: bool, alt: bool) -> Option<NavKey> {
    if matches!(physical, PhysicalKey::Code(KeyCode::F2 | KeyCode::F3 |
        KeyCode::F4 | KeyCode::F5 | KeyCode::F6 | KeyCode::F7))
        && !crate::hotkey::accept_function_command(ctrl, shift, alt, repeat) {
        return None;
    }
    // Num Lock off (and some accessibility input) reports a physical numpad
    // position with a logical navigation key. Respect its OS meaning; digits
    // with Num Lock on must remain text/quick-copy input.
    if let winit::keyboard::Key::Named(key) = logical {
        use winit::keyboard::NamedKey;
        let navigation = match key {
            NamedKey::ArrowUp => Some(NavKey::Up),
            NamedKey::ArrowDown => Some(NavKey::Down),
            NamedKey::ArrowLeft => Some(NavKey::Left),
            NamedKey::ArrowRight => Some(NavKey::Right),
            NamedKey::Home => Some(NavKey::Home),
            NamedKey::End => Some(NavKey::End),
            NamedKey::PageUp => Some(NavKey::PageUp),
            NamedKey::PageDown => Some(NavKey::PageDown),
            NamedKey::Delete => Some(NavKey::Delete),
            _ => None,
        };
        if navigation.is_some() { return navigation; }
    }
    match physical {
        PhysicalKey::Code(KeyCode::ArrowUp) => Some(NavKey::Up),
        PhysicalKey::Code(KeyCode::ArrowDown) => Some(NavKey::Down),
        PhysicalKey::Code(KeyCode::PageUp) => Some(NavKey::PageUp),
        PhysicalKey::Code(KeyCode::PageDown) => Some(NavKey::PageDown),
        PhysicalKey::Code(KeyCode::Home) => Some(NavKey::Home),
        PhysicalKey::Code(KeyCode::End) => Some(NavKey::End),
        PhysicalKey::Code(KeyCode::ArrowRight) => Some(NavKey::Right),
        PhysicalKey::Code(KeyCode::ArrowLeft) => Some(NavKey::Left),
        // Ctrl/Cmd+Enter: paste the selection as plain text (formatting stripped)
        PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) if ctrl => Some(NavKey::PasteText),
        PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter) => Some(NavKey::Enter),
        PhysicalKey::Code(KeyCode::Delete) => Some(NavKey::Delete),
        PhysicalKey::Code(KeyCode::Backspace) => Some(NavKey::Backspace),
        PhysicalKey::Code(KeyCode::Escape) => Some(NavKey::Esc),
        PhysicalKey::Code(KeyCode::Tab) => Some(NavKey::Tab), // source filter
        PhysicalKey::Code(KeyCode::KeyA) if ctrl => Some(NavKey::SelectAll),
        PhysicalKey::Code(KeyCode::F2) => Some(NavKey::QueueView),
        PhysicalKey::Code(KeyCode::F3) => Some(NavKey::QueueAdd),
        PhysicalKey::Code(KeyCode::F4) => Some(NavKey::QueueReset),
        PhysicalKey::Code(KeyCode::F5) => Some(NavKey::QueueReplay),
        PhysicalKey::Code(KeyCode::F7) => Some(NavKey::QueueShortcut),
        PhysicalKey::Code(KeyCode::F6) => Some(NavKey::QueueCombine),
        PhysicalKey::Code(KeyCode::KeyT) if ctrl => Some(NavKey::Tags),
        PhysicalKey::Code(KeyCode::KeyP) if ctrl => Some(NavKey::Pin),
        PhysicalKey::Code(KeyCode::KeyZ) if ctrl => Some(NavKey::Undo),
        // Ctrl/Cmd+0..9: quick-copy the nth row from the top
        PhysicalKey::Code(code) if ctrl => quick_digit(code).map(NavKey::Quick),
        _ => None,
    }
}

/// Ctrl/Cmd+digit → quick-copy slot (0 = the top clip).
fn quick_digit(code: KeyCode) -> Option<u8> {
    Some(match code {
        KeyCode::Digit0 | KeyCode::Numpad0 => 0,
        KeyCode::Digit1 | KeyCode::Numpad1 => 1,
        KeyCode::Digit2 | KeyCode::Numpad2 => 2,
        KeyCode::Digit3 | KeyCode::Numpad3 => 3,
        KeyCode::Digit4 | KeyCode::Numpad4 => 4,
        KeyCode::Digit5 | KeyCode::Numpad5 => 5,
        KeyCode::Digit6 | KeyCode::Numpad6 => 6,
        KeyCode::Digit7 | KeyCode::Numpad7 => 7,
        KeyCode::Digit8 | KeyCode::Numpad8 => 8,
        KeyCode::Digit9 | KeyCode::Numpad9 => 9,
        _ => return None,
    })
}

/// Synthesizes the paste shortcut (Ctrl+V, or Cmd+V on macOS) into the focused
/// app via `rdev::simulate` (auto-paste). Output-only: it injects keystrokes,
/// never reads them, so the input-privacy guarantee is untouched (golden rule
/// 1); and being a `simulate` call it avoids the macOS TIS *listen* crash path
/// (LNR-0005).
#[cfg(not(target_os = "macos"))]
fn paste_synthesize() -> bool {
    let mut ok = true;
    for event in paste_events(cfg!(target_os = "macos")) {
        ok &= rdev::simulate(&event).is_ok();
    }
    ok
}

/// Output-only neutralization prevents still-held panel modifiers from turning
/// a fast pick into paste-special or another shortcut. Never reads input state.
#[cfg(any(not(target_os = "macos"), test))]
fn paste_events(mac: bool) -> Vec<rdev::EventType> {
    use rdev::{EventType::*, Key::*};
    let mut events: Vec<_> = [ShiftLeft, ShiftRight, ControlLeft, ControlRight, Alt, AltGr]
        .into_iter().map(KeyRelease).collect();
    if mac {
        events.extend([KeyRelease(MetaLeft), KeyRelease(MetaRight)]);
    }
    // Leave Win/Super alone outside macOS: a lone Win-up can open Start.
    let modifier = if mac { MetaLeft } else { ControlLeft };
    events.extend([KeyPress(modifier), KeyPress(KeyV), KeyRelease(KeyV), KeyRelease(modifier)]);
    events
}

#[cfg(any(not(windows), test))]
fn consume_self_copy(marker: &mut Option<isize>, observation: Option<isize>) -> bool {
    if observation.is_none() || *marker != observation { return false; }
    *marker = None;
    true
}

#[cfg(any(windows, target_os = "macos", test))]
#[derive(Default)]
struct GenerationPoll {
    handled: Option<isize>,
    pending: Option<(isize, SourceEpoch)>,
}

#[cfg(any(windows, target_os = "macos", test))]
impl GenerationPoll {
    fn reset_at(&mut self, cutover: isize) {
        self.handled = Some(cutover);
        self.pending = None;
    }
    fn poll<T>(
        &mut self,
        current: isize,
        snapshot: SourceEpoch,
        read: impl FnOnce(&SourceEpoch) -> Result<Option<T>, ()>,
    ) -> Option<(T, SourceEpoch)> {
        // A busy clipboard can delay source lookup across a policy change.
        // Use this generation's original rules through both read and delivery.
        let snapshot = match self.pending.take() {
            Some((sequence, original)) if sequence == current => original,
            _ => snapshot,
        };
        if *self.handled.get_or_insert(current) == current { return None; }
        match read(&snapshot) {
            Ok(observation) => {
                self.handled = Some(current);
                observation.map(|value| (value, snapshot))
            }
            Err(()) => {
                self.pending = Some((current, snapshot));
                None
            }
        }
    }
}

#[cfg(any(target_os = "linux", test))]
fn stable_text(last: &mut Option<(Option<u32>, String)>, baseline: &mut bool, before: Option<u32>,
    after: Option<u32>, observed: Option<String>) -> Option<String> {
    if before != after { return None; }
    let observed = observed.map(|text| (after, text));
    let skip = std::mem::take(baseline) || observed == *last;
    last.clone_from(&observed);
    let observed = observed.map(|(_, text)| text);
    if skip { None } else { observed }
}

/// Resynchronize silently across pauses. Native generation checks avoid reading
/// a marked payload on later polls or mistaking an old clipboard for a new copy.
fn spawn_clipboard_watcher(tx: Sender<ClipCapture>, suppress: Suppress, capture: Arc<AtomicU64>,
    policy: crate::capture_policy::SourcePolicy,
    boundary: Arc<crate::capture_boundary::CaptureBoundary>) {
    let mut seen_epoch = capture.load(Ordering::Acquire);
    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        use super::mac_clipboard as native;
        #[cfg(windows)]
        use super::win_privacy as native;
        #[cfg(any(windows, target_os = "macos"))]
        let mut generation = GenerationPoll { handled: boundary.generation(seen_epoch), ..Default::default() };
        #[cfg(target_os = "linux")]
        let _ = boundary;
        #[cfg(target_os = "linux")]
        let Ok(mut cb) = arboard::Clipboard::new() else { return };
        #[cfg(target_os = "linux")]
        let mut last = None;
        #[cfg(target_os = "linux")]
        let mut previous_read: Option<(Option<u32>, Option<String>, SourceEpoch)> = None;
        #[cfg(target_os = "linux")]
        let mut excluded_owner = None;
        #[cfg(target_os = "linux")]
        let source_probe = super::linux_clipboard::SourceProbe::open();
        #[cfg(target_os = "linux")]
        let mut baseline = true;
        loop {
            std::thread::sleep(CLIP_POLL);
            let epoch = capture.load(Ordering::Acquire);
            if epoch != seen_epoch {
                #[cfg(any(windows, target_os = "macos"))]
                {
                    let Some(cutover) = boundary.generation(epoch) else { continue; };
                    generation.reset_at(cutover);
                }
                seen_epoch = epoch;
                #[cfg(target_os = "linux")]
                { baseline = true; last = None; previous_read = None; excluded_owner = None; }
            }
            if !epoch.is_multiple_of(2) { continue; }
            #[cfg(target_os = "linux")]
            let snapshot = policy.snapshot();
            #[cfg(any(windows, target_os = "macos"))]
            let ((text, source, formats), snapshot) = {
                let current = native::generation();
                let snapshot = policy.snapshot_for(current);
                let Some(copy) = generation.poll(current, snapshot, |snapshot| {
                    #[cfg(windows)]
                    { native::observe(current, &suppress, |s| snapshot.allows(s)) }
                    #[cfg(target_os = "macos")]
                    {
                        let mut marker = suppress.lock().unwrap_or_else(|e| e.into_inner());
                        if consume_self_copy(&mut marker, Some(current)) { return Ok(None); }
                        drop(marker);
                        Ok(native::observe(current, |s| snapshot.allows(s)))
                    }
                }) else { continue };
                copy
            };
            #[cfg(target_os = "linux")]
            let (text, source, formats) = {
                let owner = source_probe.as_ref().and_then(|probe| probe.owner());
                let source = owner.and_then(|id| source_probe.as_ref()?.name(id));
                if let Some((previous, _, _)) = previous_read.as_ref().filter(|(_, name, p)| !p.allows(name.as_deref())) {
                    excluded_owner = Some(*previous);
                    last = None;
                }
                if !snapshot.allows(source.as_deref()) {
                    // Clear the old comparison text, and resync this owner's
                    // first permitted observation after restoration.
                    last = None;
                    previous_read = None;
                    excluded_owner = Some(owner);
                    continue;
                };
                if excluded_owner.take() == Some(owner) { baseline = true; }
                previous_read = Some((owner, source.clone(), snapshot.clone()));
                let observed = cb.get_text().ok();
                let after = source_probe.as_ref().and_then(|probe| probe.owner());
                if !snapshot.allows(source.as_deref()) { last = None; excluded_owner = Some(owner); continue; }
                let Some(text) = stable_text(&mut last, &mut baseline, owner, after, observed)
                    else { continue };
                let mut marker = suppress.lock().unwrap_or_else(|e| e.into_inner());
                if consume_self_copy(&mut marker, owner.map(|id| id as isize)) { continue; }
                (text, source, None)
            };
            if !snapshot.allows(source.as_deref()) { continue; }
            if tx.send(ClipCapture { text, source, formats, capture_epoch: epoch, policy: snapshot }).is_err() {
                return;
            }
        }
    });
}

pub fn run() {
    #[cfg(windows)]
    crate::sound::set_player(super::windows_sound::play);
    crate::sound::init();

    let (tx, rx) = std::sync::mpsc::channel();
    let suppress: Suppress = Arc::new(Mutex::new(None));
    let st = Persist::load();

    // daily GitHub release check (ADR-0009)
    crate::update::set_enabled(st.auto_update);
    crate::update::spawn_checker();

    let event_loop = match EventLoop::<HotkeyEvent>::with_user_event().build() {
        Ok(el) => el,
        Err(_) => return,
    };
    let hotkey = RegisteredHotkey::new(event_loop.create_proxy());
    let spec = st.hotkey.clone();
    let pet = Pet::new(st);
    #[cfg(windows)]
    {
        pet.capture_boundary.install(&pet.capture_epoch, super::win_privacy::generation);
        pet.source_policy.set_generation_reader(super::win_privacy::generation);
    }
    #[cfg(target_os = "macos")]
    {
        pet.capture_boundary.install(&pet.capture_epoch, super::mac_clipboard::generation);
        pet.source_policy.set_generation_reader(super::mac_clipboard::generation);
    }
    spawn_clipboard_watcher(tx, suppress.clone(), pet.capture_epoch.clone(), pet.source_policy.clone(), pet.capture_boundary.clone());
    let mut app = PortableApp::new(pet, rx, suppress, hotkey, String::new());
    app.apply_new_hotkey(&spec);
    event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + TICK));
    let _ = event_loop.run_app(&mut app);
}

#[cfg(all(test, target_os = "linux"))]
#[path = "x11_input_tests.rs"]
mod x11_input_tests;

#[cfg(test)]
mod paste_tests {
    use super::*;

    #[test]
    fn numpad_navigation_respects_the_logical_key_and_num_lock() {
        use winit::keyboard::{Key, NamedKey};
        for (code, logical, want) in [
            (KeyCode::Numpad2, NamedKey::ArrowDown, NavKey::Down),
            (KeyCode::Numpad8, NamedKey::ArrowUp, NavKey::Up),
            (KeyCode::Numpad4, NamedKey::ArrowLeft, NavKey::Left),
            (KeyCode::Numpad6, NamedKey::ArrowRight, NavKey::Right),
            (KeyCode::Numpad7, NamedKey::Home, NavKey::Home),
            (KeyCode::Numpad1, NamedKey::End, NavKey::End),
        ] {
            assert!(nav_from_key_parts(PhysicalKey::Code(code), &Key::Named(logical), false, false, false, false) == Some(want));
        }
        assert!(nav_from_key_parts(PhysicalKey::Code(KeyCode::Numpad2), &Key::Character("2".into()), false, false, false, false).is_none());
    }

    #[test]
    fn restored_source_cannot_retroactively_allow_an_unpolled_private_generation() {
        use std::sync::atomic::AtomicIsize;
        let policy = crate::capture_policy::SourcePolicy::new(&["Writer".into()]);
        let sequence = Arc::new(AtomicIsize::new(11));
        let reader = sequence.clone();
        policy.set_generation_reader(move || reader.load(Ordering::Acquire));
        // No watcher snapshot exists yet for 11; restoration must remember it.
        policy.update("Writer", &[]);
        assert!(!policy.snapshot_for(11).allows(Some("Writer")));
        assert!(policy.snapshot_for(11).allows(Some("Mail")), "unrelated sources remain eligible");
        assert!(policy.snapshot_for(12).allows(Some("Writer")), "a genuinely new copy is allowed");
        // Repeated changes at one generation must not erase its earlier restriction.
        policy.update("Mail", &["Mail".into()]);
        policy.update("Mail", &[]);
        assert!(!policy.snapshot_for(11).allows(Some("Writer")));
        assert!(!policy.snapshot_for(11).allows(Some("Mail")));
    }

    #[test]
    fn action_cutover_rejects_old_generation_and_accepts_first_new_copy_once() {
        let policy = crate::capture_policy::SourcePolicy::new(&[]);
        let mut poll = GenerationPoll::default();
        poll.reset_at(10);
        assert!(poll.poll::<()>(10, policy.snapshot(), |_| panic!("old clipboard resurrected")).is_none());
        assert!(poll.poll::<()>(11, policy.snapshot(), |_| Err(())).is_none());
        poll.reset_at(11); // Delete/pause/resume invalidates the locked old observation.
        assert!(poll.poll::<()>(11, policy.snapshot(), |_| panic!("deleted copy read again")).is_none());
        let (text, _) = poll.poll(12, policy.snapshot(), |_| Ok(Some("fresh after action"))).unwrap();
        assert_eq!(text, "fresh after action");
        assert!(poll.poll::<()>(12, policy.snapshot(), |_| panic!("handled twice")).is_none());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn staged_replay_and_combine_retry_the_requested_output_after_failure() {
        for combine in [false, true] {
            for all_complete in [false, true] {
                let mut pet = Pet::new(Persist::default());
                pet.clips = crate::clipboard::ClipStore::default();
                pet.on_copy("A".into(), None, None);
                pet.open_panel();
                pet.panel_nav(NavKey::QueueAdd);
                pet.on_copy("B".into(), None, None);
                pet.panel_nav(NavKey::QueueAdd);
                assert_eq!(pet.next_queue_pick().unwrap().text, "A");
                pet.finish_queue_pick(true);
                if all_complete {
                    assert_eq!(pet.next_queue_pick().unwrap().text, "B");
                    pet.finish_queue_pick(true);
                }
                pet.panel_nav(NavKey::QueueView);
                let pick = pet.panel_nav(if combine { NavKey::QueueCombine } else { NavKey::QueueReplay }).unwrap();
                let want = if combine { "A\nB" } else if all_complete { "B" } else { "A" };
                assert_eq!(pick.text, want);
                let mut staged = Some(pick.plain_only);
                pet.panel.queue_target_pending = true;
                pet.queue_message(crate::i18n::QueueText::Target);
                pet.panel_nav(NavKey::QueueShortcut);
                assert!(matches!(pet.panel.queue_status, Some(crate::i18n::QueueText::Target)));
                assert!(matches!(pet.panel.queue_shortcut_status(), crate::i18n::QueueText::NextKey));
                let attempt = destination_queue_pick(&mut pet, &mut staged).unwrap();
                assert_eq!(attempt.text, want);
                // Clipboard lock, missing target, or failed OS output: no acknowledgement.
                finish_queue_attempt(&mut pet, &mut staged, false);
                assert!(staged.is_some(), "a failed staged action must keep its shortcut active");
                assert_eq!(destination_queue_pick(&mut pet, &mut staged).unwrap().text, want);
                finish_queue_attempt(&mut pet, &mut staged, true);
                assert!(staged.is_none());
                assert!(!pet.panel.queue_target_pending);
                assert_eq!(pet.panel.queue.next().map(|c| c.text.as_str()), if all_complete { None } else { Some("B") });
            }
        }
    }

    #[test]
    fn modified_or_repeated_local_commands_do_not_change_preferences() {
        for code in [KeyCode::KeyR, KeyCode::KeyE, KeyCode::KeyA, KeyCode::KeyQ] {
            assert_eq!(local_command(code, ModifiersState::empty(), false), Some(code));
            for mods in [ModifiersState::CONTROL, ModifiersState::SHIFT, ModifiersState::ALT, ModifiersState::SUPER] {
                assert!(local_command(code, mods, false).is_none(), "modified {code:?}: {mods:?}");
            }
            assert!(local_command(code, ModifiersState::empty(), true).is_none(), "held {code:?}");
        }
    }
    #[test]
    fn excluded_payload_never_reads_and_pending_source_stays_revoked_after_restore() {
        let mut pet = Pet::new(Persist::default());
        pet.clips = crate::clipboard::ClipStore::default();
        let policy = pet.source_policy.clone();
        let pending = |source: &str| {
            let snapshot = policy.snapshot();
            snapshot.allows(Some(source)).then(|| ClipCapture {
                capture_epoch: 0, source: Some(source.into()), text: format!("synthetic {source}"), formats: None, policy: snapshot,
            })
        };
        let old = pending("Editor").unwrap();
        let unrelated = pending("Mail").unwrap();
        let toggle = crate::menu::MenuAction::ToggleExcludedSource("EDITOR".into());
        pet.apply_menu_action(toggle.clone());
        let before_source_lookup = policy.snapshot();
        assert!(pending("editor").is_none());
        pet.apply_menu_action(toggle);
        assert!(!before_source_lookup.allows(Some("editor")), "lookup delayed across restore must skip the payload");
        old.deliver(&mut pet);
        assert!(pet.clips.is_empty());
        unrelated.deliver(&mut pet);
        assert_eq!(pet.clips.len(), 1);
        pending("Editor").unwrap().deliver(&mut pet);
        assert_eq!(pet.clips.len(), 2);
    }

    #[test]
    fn privacy_two_capture_gestures_before_frame_invalidate_event() {
        let mut p = Pet::new(Persist::default());
        let watcher = p.capture_epoch.clone();
        let pending = watcher.load(Ordering::Acquire);
        p.apply_menu_action(crate::menu::MenuAction::ToggleCapture);
        assert_eq!(watcher.load(Ordering::Acquire), pending + 1);
        p.apply_menu_action(crate::menu::MenuAction::ToggleCapture);
        assert_eq!(watcher.load(Ordering::Acquire), pending + 2);
    }

    #[test]
    fn privacy_unrelated_read_does_not_acknowledge_later_self_copy() {
        let mut marker = Some(10);
        assert!(!consume_self_copy(&mut marker, Some(9)));
        assert!(consume_self_copy(&mut marker, Some(10)));
        assert!(!consume_self_copy(&mut marker, Some(10)));
    }

    #[test]
    fn superseded_self_write_does_not_suppress_later_external_same_text() {
        let mut marker = Some(10);
        // Own Y at 10 was superseded by external X at 11 and external Y at 12.
        assert!(!consume_self_copy(&mut marker, Some(11)));
        assert!(!consume_self_copy(&mut marker, Some(12)));
        assert!(!consume_self_copy(&mut marker, None));
    }

    #[test]
    fn older_inflight_same_text_does_not_clear_newer_own_write() {
        let mut marker = Some(10);
        // Text is Y in both observations. Only generation 10 is our write.
        assert!(!consume_self_copy(&mut marker, Some(9)));
        assert!(consume_self_copy(&mut marker, Some(10)));
    }

    #[test]
    fn privacy_locked_generation_keeps_its_source_epoch_through_retries() {
        use crate::capture_policy::SourcePolicy;
        let editor = Some("Editor");
        let blocked = vec!["editor".into()];
        let policy = SourcePolicy::new(&blocked);
        let mut poll = GenerationPoll::default();
        assert!(poll.poll::<()>(4, policy.snapshot(), |_| panic!("initial baseline")).is_none());
        assert!(poll.poll::<()>(5, policy.snapshot(), |_| Err(())).is_none());
        policy.update("editor", &[]);
        assert!(poll.poll::<()>(5, policy.snapshot(), |_| Err(())).is_none());
        let mut payload_reads = 0;
        let old = poll.poll(5, policy.snapshot(), |s| Ok(s.allows(editor).then(|| {
            payload_reads += 1;
            "old payload"
        })));
        assert_eq!(payload_reads, 0, "excluded bytes must never be read");
        assert!(old.is_none(), "restoration must never authorize the locked generation");
        assert!(poll.pending.is_none());
        assert!(poll.poll::<()>(5, policy.snapshot(), |_| panic!("handled twice")).is_none());
        let (fresh, snapshot) = poll.poll(6, policy.snapshot(), |s| Ok(s.allows(editor).then_some("new payload"))).unwrap();
        assert_eq!(fresh, "new payload");
        assert!(snapshot.allows(editor));
    }

    #[test]
    fn privacy_pending_generation_handles_supersession_and_pause_resync() {
        use crate::capture_policy::SourcePolicy;
        let policy = SourcePolicy::new(&[]);
        let mut poll = GenerationPoll::default();
        assert!(poll.poll::<()>(1, policy.snapshot(), |_| panic!("baseline")).is_none());
        assert!(poll.poll::<()>(2, policy.snapshot(), |_| Err(())).is_none());
        policy.update("Editor", &["editor".into()]);
        policy.update("Editor", &[]);
        let (_, original) = poll.poll(2, policy.snapshot(), |s| Ok(s.allows(Some("Mail")).then_some(()))).unwrap();
        assert!(!original.allows(Some("Editor")), "UI delivery must use the original epoch");
        assert!(poll.poll::<()>(3, policy.snapshot(), |_| Err(())).is_none());
        policy.update("Editor", &["editor".into()]);
        policy.update("Editor", &[]);
        assert!(poll.poll(4, policy.snapshot(), |s| Ok(s.allows(Some("Editor")).then_some(()))).is_some(),
            "a newer generation supersedes a busy generation");
        assert!(poll.poll::<()>(5, policy.snapshot(), |_| Err(())).is_none());
        poll = GenerationPoll::default(); // The watcher drops pending reads on each pause/resume epoch change.
        assert!(poll.poll::<()>(5, policy.snapshot(), |_| panic!("must resync silently")).is_none());
        assert!(poll.poll(6, policy.snapshot(), |_| Ok(Some(()))).is_some());
    }

    #[test]
    fn x11_same_text_from_another_owner_reaches_history() {
        let mut marker = Some(17);
        let mut last = None;
        let mut baseline = false;
        for owner in [17, 23] {
            let text = stable_text(&mut last, &mut baseline, Some(owner), Some(owner), Some("Y".into()));
            assert_eq!(text.as_deref(), Some("Y"));
            assert_eq!(consume_self_copy(&mut marker, Some(owner as isize)), owner == 17);
        }
        assert!(!consume_self_copy(&mut None, None));
    }

    #[test]
    fn privacy_unstable_x11_owner_does_not_emit_or_update_baseline() {
        let mut last = Some((Some(1), "old".into()));
        let mut baseline = false;
        assert!(stable_text(&mut last, &mut baseline, Some(1), Some(2), Some("secret".into())).is_none());
        assert_eq!(last.as_ref().map(|(_, text)| text.as_str()), Some("old"));
        assert_eq!(stable_text(&mut last, &mut baseline, Some(2), Some(2), Some("secret".into())).as_deref(), Some("secret"));
    }

    #[test]
    fn synthesized_paste_clears_hotkey_modifiers_before_clean_paste() {
        use rdev::{EventType::*, Key::*};
        for mac in [false, true] {
            let events = paste_events(mac);
            let modifier = if mac { MetaLeft } else { ControlLeft };
            assert_eq!(&events[events.len()-4..], &[KeyPress(modifier), KeyPress(KeyV), KeyRelease(KeyV), KeyRelease(modifier)]);
            for key in [ShiftLeft, ShiftRight, ControlLeft, ControlRight, Alt, AltGr] {
                assert!(events[..events.len()-4].contains(&KeyRelease(key)), "hotkey modifiers cannot alter paste");
            }
            assert!(events[..events.len()-4].iter().all(|event| matches!(event, KeyRelease(_))));
        }
    }
}
