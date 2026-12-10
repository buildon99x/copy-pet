//! Native Win32 backend: a per-pixel-alpha layered window (transparent pixels
//! are click-through), registered shortcuts without global input monitoring,
//! a clipboard-format listener feeding `crate::clipboard`, a global panel
//! hotkey (Win+Shift+V by default, configurable — see [`crate::hotkey`]),
//! and a Shell notification-area (tray) icon with a localized context menu.
//! This is the release target on Windows; the cross-platform simulation
//! lives in [`crate::pet::Pet`].
//!
//! While the clipboard panel is open the window temporarily drops
//! `WS_EX_NOACTIVATE` and takes focus so the search box can receive
//! keyboard input (incl. IME-composed Hangul via WM_CHAR).

use super::win_privacy::write_format;
use crate::clip_image::MAX_IMAGE_BYTES;
#[cfg(test)]
use crate::clip_image::ClipImage;
use crate::clipboard::{b64_encode, RichFormats};
#[cfg(test)]
use crate::clipboard::b64_decode;
use crate::hotkey::{self, Hotkey};
use crate::i18n::{self, t, Lang, Msg};
use crate::menu::MenuAction;
use crate::panel::{fit_delta, Layout, NavKey, PanelDrag, Rect};
use crate::pet::{window_size, ClipPick, Pet, SCALES};
use crate::render::{self, Badge};
use crate::state::{Persist};
use crate::update;
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::DataExchange::{
    AddClipboardFormatListener, CloseClipboard, EmptyClipboard, GetClipboardData,
    GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW,
    RemoveClipboardFormatListener,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{
    GlobalLock, GlobalSize, GlobalUnlock,
};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::{
    CreateMutexW,
    Sleep,
};
use windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, RegisterHotKey, ReleaseCapture, SendInput, SetCapture, SetFocus, TrackMouseEvent,
    IsWindowEnabled,
    UnregisterHotKey, INPUT, INPUT_KEYBOARD, KEYEVENTF_KEYUP, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
    MOD_SHIFT, MOD_WIN, TME_LEAVE, TRACKMOUSEEVENT, VK_CONTROL,
};
use windows_sys::Win32::UI::Shell::{
    ExtractIconExW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const WM_TRAY: u32 = WM_APP + 1;
// WM_MOUSELEAVE lives in Win32::UI::Controls in windows-sys; define it locally.
const WM_MOUSELEAVE: u32 = 0x02A3;
/// Standard clipboard format CF_UNICODETEXT (avoids the Win32_System_Ole
/// feature for one constant).
const CF_UNICODETEXT: u32 = 13;
const TIMER_ID: usize = 1;
const TICK_MS: u32 = 33;
const HOTKEY_ID: i32 = 1;

// menu command ids
const CMD_LOCK: usize = 11;
const CMD_AUTOSTART: usize = 12;
const CMD_ABOUT: usize = 14;
const CMD_EXIT: usize = 15;
const CMD_PANEL: usize = 16;
const CMD_PASTEONSELECT: usize = 57;
const CMD_CAPTURE: usize = 17;
const CMD_UPDATE: usize = 18;
const CMD_AUTOUPDATE: usize = 19;
const CMD_AUTOCLOSE: usize = 23;
const CMD_GITHUB: usize = 24;
const CMD_SIZE0: usize = 20; // ..=22
const CMD_SOUND0: usize = 30; // ..=32
const CMD_CAT_PICKER: usize = 40;
const CMD_LANG_EN: usize = 50;
const CMD_LANG_KO: usize = 51;
const CMD_WINLEVEL0: usize = 52; // 52 top, 53 normal, 54 hide
const CMD_HOTKEY: usize = 55;
const CMD_APP_MANAGER: usize = 64;

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---- app state -------------------------------------------------------------

struct App {
    hwnd: HWND,
    accessibility: Option<super::win_accessibility::Bridge>,
    fly_accessibility: Option<super::win_accessibility::Bridge>,
    // surface
    mem_dc: HDC,
    dib: HBITMAP,
    bits: *mut u8,
    w: i32,
    h: i32,
    pm: tiny_skia::Pixmap,
    // simulation
    pet: Pet,
    // clipboard
    ocr: Option<super::win_ocr::Job>,
    ocr_preview_owner: Option<HWND>,
    suppress_clip: Option<super::win_privacy::ClipboardIdentity>,
    observed_clip: Option<super::win_privacy::ClipboardIdentity>,
    retry_capture: Option<(u32, u64)>,
    capture_worker: super::win_capture::Worker,
    output_worker: super::win_output::Worker,
    app_catalog: super::app_catalog::AppCatalogWorker,
    manager_active: bool,
    pending_output: Option<PendingOutput>,
    output_serial: u64,
    close_requested: bool,
    // interaction
    mouse_down: bool,
    drag_moved: bool,
    /// A panel-card drag (header move / grip resize) is in progress; the
    /// cursor delta is fed to `Pet::panel_drag_update` in screen pixels
    /// because the window itself moves/resizes under the cursor.
    panel_drag: bool,
    drag_cursor: POINT,
    drag_win: (i32, i32),
    hover_tracking: bool,
    hover_bridge: bool,
    pending_surrogate: Option<u16>,
    // win handles
    icon: HICON,
    taskbar_created: u32,
    /// Display label of the actually registered panel hotkey (tray menu,
    /// About dialog); empty when no hotkey could be registered.
    hotkey_label: String,
    /// The window that had focus when the panel was opened — where auto-paste
    /// (`paste_on_select`) sends the synthesized Ctrl+V. Null until captured.
    paste_target: Option<super::win_focus::PasteTarget>,
    // ---- caret-anchored flyout panel (hotkey path): its own layered window --
    /// Second layered window that hosts the panel at the text caret (Win+V
    /// parity), independent of the cat window so the cat never moves.
    flyout_hwnd: HWND,
    fly_mem_dc: HDC,
    fly_dib: HBITMAP,
    fly_bits: *mut u8,
    fly_w: i32,
    fly_h: i32,
    fly_pm: tiny_skia::Pixmap,
    /// Screen-pixel anchor (caret bottom-left, else the mouse cursor) captured
    /// at the hotkey before we steal focus; the flyout opens its card here.
    flyout_anchor: Option<(i32, i32)>,
    /// A flyout header-move drag is in progress (moves the flyout window
    /// itself, not the card offset — the flyout position is ephemeral).
    fly_move: bool,
}

/// Immutable output intent. No retained full-resolution image copy lives here.
struct PendingOutput {
    serial: u64,
    epoch: u64,
    sequence: u32,
    paste: bool,
    target: Option<super::win_focus::PasteTarget>,
    focus: Option<super::win_focus::PendingRestore>,
    clip: (u64, u64),
    deadline: std::time::Instant,
    ready: Option<super::win_output::Prepared>,
}

fn output_clip_current(pet: &mut Pet, origin: (u64, u64)) -> bool {
    let clip = pet.clips.get(origin.0);
    clip.is_some_and(|clip| clip.image_generation == origin.1 && clip.image.is_some()
        && (clip.pinned || pet.st.retention_days == 0 || clip.ts >= crate::clipboard::now_ts()
            .saturating_sub(u64::from(pet.st.retention_days) * 86_400)))
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` with the app if it exists and is not already borrowed
/// (re-entrant wndproc calls during modal loops simply skip).
fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            guard.as_mut().map(f)
        } else {
            None
        }
    })
}

/// Current screen-pixel cursor position.
fn cursor_pos() -> POINT {
    let mut pt = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut pt) };
    pt
}

/// The panel card's screen-pixel rect given the window's top-left origin.
fn card_rect(origin_x: f32, origin_y: f32, l: &Layout) -> Rect {
    Rect {
        x: origin_x + l.card_x,
        y: origin_y + l.card_y,
        w: l.card_w,
        h: l.card_h,
    }
}

/// Top-left of `hwnd` in screen pixels.
fn hwnd_top_left(hwnd: HWND) -> (i32, i32) {
    let mut rc = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe { GetWindowRect(hwnd, &mut rc) };
    (rc.left, rc.top)
}

impl App {
    unsafe fn accessibility_key(&mut self, hwnd: HWND, key: u16, repeat: bool) -> bool {
        let ctrl = GetKeyState(0x11) < 0;
        let shift = GetKeyState(0x10) < 0;
        if ctrl && key == 0x75 && !repeat && !self.pet.panel_open() { self.pet.set_companion_keyboard_controls(true); }
        if key == 0x1b { self.pet.set_companion_keyboard_controls(false); }
        if GetKeyState(0x12) < 0 || GetKeyState(0x5b) < 0 || GetKeyState(0x5c) < 0 { return false; }
        let bridge = if hwnd == self.flyout_hwnd { &mut self.fly_accessibility } else { &mut self.accessibility };
        let Some(bridge) = bridge.as_mut() else { return false; };
        let (handled, command) = bridge.key(&self.pet, key, ctrl, shift, repeat);
        if let Some(command) = command {
            if matches!(command, crate::accessibility::Command::Focus) && !self.pet.panel_open() { self.pet.set_companion_keyboard_controls(true); }
            let pick = self.pet.apply_accessibility_command(command);
            if hwnd == self.flyout_hwnd { self.after_flyout_action(pick); }
            else if let Some(pick) = pick { self.copy_back(pick); }
        }
        if handled { self.apply_size(); self.update_accessibility(); }
        handled
    }
    fn update_accessibility(&mut self) {
        if let Some(bridge) = self.accessibility.as_mut() { bridge.update(&self.pet); }
        if let Some(bridge) = self.fly_accessibility.as_mut() { bridge.update(&self.pet); }
    }

    unsafe fn accessibility_actions(&mut self, hwnd: HWND) {
        if self.ocr_preview_owner.is_some() || IsWindowEnabled(hwnd) == 0 {
            if let Some(bridge) = self.accessibility.as_mut() { bridge.discard_requests(); }
            if let Some(bridge) = self.fly_accessibility.as_mut() { bridge.discard_requests(); }
            return;
        }
        // Bound work per dispatch even if an AT submits repeated requests.
        for _ in 0..32 {
            let bridge = if hwnd == self.flyout_hwnd { &mut self.fly_accessibility } else { &mut self.accessibility };
            let command = bridge.as_mut().and_then(|bridge| bridge.command(&self.pet));
            let Some(command) = command else { break; };
            if !self.pet.panel_open() {
                self.capture_paste_target();
            }
            if matches!(command, crate::accessibility::Command::Focus | crate::accessibility::Command::SelectClip(_) | crate::accessibility::Command::BeginSearch | crate::accessibility::Command::BeginTags(_)) {
                SetForegroundWindow(hwnd); SetFocus(hwnd);
            }
            if matches!(command, crate::accessibility::Command::Focus) && !self.pet.panel_open() { self.pet.set_companion_keyboard_controls(true); }
            let pick = self.pet.apply_accessibility_command(command);
            if hwnd == self.flyout_hwnd { self.after_flyout_action(pick); }
            else if let Some(pick) = pick { self.copy_back(pick); }
            self.apply_size();
        }
        self.update_accessibility();
    }
    fn window_pos(&self) -> (i32, i32) {
        hwnd_top_left(self.hwnd)
    }

    /// Client coords (from an lParam) in physical pixels. The panel is
    /// hit-tested at scale 1.0 (its coords are physical) and `Pet::cat_point`
    /// divides by the cat scale itself, so neither needs pre-division.
    fn client_xy(&self, lp: LPARAM) -> (f32, f32) {
        let cx = (lp & 0xFFFF) as i16 as f32;
        let cy = ((lp >> 16) & 0xFFFF) as i16 as f32;
        (cx, cy)
    }

    /// Signed rotation amount from a `WM_MOUSEWHEEL`/`WM_MOUSEHWHEEL` wParam
    /// (high word, `WHEEL_DELTA` units — positive is away from the user).
    fn wheel_delta(wp: WPARAM) -> i32 {
        ((wp >> 16) & 0xFFFF) as i16 as i32
    }

    /// Puts panel-picked text on the OS clipboard; our own change is
    /// suppressed once in WM_CLIPBOARDUPDATE. When `pick.paste` (always for a
    /// caret-anchored flyout pick — Win+V parity — or the `paste_on_select`
    /// setting for the embedded panel), it then restores focus to the app that
    /// was active when the panel opened and synthesizes Ctrl+V there.
    fn copy_back(&mut self, pick: ClipPick) {
        self.output_pick(pick, true);
    }

    fn output_pick(&mut self, mut pick: ClipPick, restore_panel_target: bool) {
        // A later explicit choice supersedes an unfinished image, including
        // a text choice. Never let slow conversion overwrite a newer output.
        self.cancel_output(false);
        if self.close_requested { return; }

        if let Some(image) = pick.image.take() {
            let epoch = self.pet.capture_epoch.load(std::sync::atomic::Ordering::Acquire);
            let sequence = unsafe { GetClipboardSequenceNumber() };
            let clip = pick.origin;
            // Preserve the distinction between no captured destination (the
            // ordinary history copy fallback) and a destination that became
            // disabled/destroyed after selection. The latter must cancel.
            let target = pick.paste.then_some(self.paste_target).flatten();
            // Transfer foreground while our panel still owns it (LNR-0008).
            // Completion may only paste if this exact control stays active.
            let focus = target.filter(|_| restore_panel_target).and_then(super::win_focus::PendingRestore::begin);
            let focused = target.is_none_or(|target| if restore_panel_target { focus.is_some() }
                else { super::win_focus::PasteTarget::external() == Some(target) });
            if let Some(clip) = clip.filter(|_| focused) {
                self.output_serial = self.output_serial.wrapping_add(1);
                self.pending_output = Some(PendingOutput {
                    serial: self.output_serial,
                    epoch,
                    sequence,
                    paste: pick.paste,
                    target, focus, clip,
                    deadline: std::time::Instant::now() + std::time::Duration::from_secs(5),
                    ready: None,
                });
                self.output_worker.submit(self.output_serial, image);
                self.pet.set_toast(t(self.pet.lang(), Msg::OutputPreparing).to_owned(), 5.0);
            } else {
                self.pet.set_toast(t(self.pet.lang(), Msg::OutputCancelled).to_owned(), 3.0);
            }
            return;
        }
        // A partial write still needs suppression. Paste needs a verified
        // current generation; ordinary text preserves best-effort rich formats.
        let write = unsafe {
            set_clipboard_rich(
                self.hwnd,
                &pick.text,
                pick.formats.as_ref(),
                pick.plain_only,
            )
        };
        let sequence = write.and_then(|write| write.acknowledge(&mut self.suppress_clip, false));
        if pick.paste && sequence.is_some() {
            if let Some(target) = self.paste_target { let _ = submit_paste(target, restore_panel_target, sequence); }
        }
    }

    fn cancel_output(&mut self, notice: bool) {
        self.output_worker.cancel();
        if self.pending_output.take().is_some() && notice {
            self.pet.set_toast(t(self.pet.lang(), Msg::OutputCancelled).to_owned(), 3.0);
        }
    }

    fn output_current(&mut self, pending: &PendingOutput) -> bool {
        if self.close_requested
            || pending.epoch != self.pet.capture_epoch.load(std::sync::atomic::Ordering::Acquire)
            || pending.sequence != unsafe { GetClipboardSequenceNumber() }
            || std::time::Instant::now() >= pending.deadline
            || (pending.focus.is_none() && pending.target.is_some_and(|target| super::win_focus::PasteTarget::external() != Some(target)))
        { return false; }
        output_clip_current(&mut self.pet, pending.clip)
    }

    fn poll_output(&mut self) {
        let Some(mut pending) = self.pending_output.take() else { return; };
        if let Some(focus) = pending.focus.as_mut() {
            match focus.poll() {
                super::win_focus::RestoreProgress::Ready => pending.focus = None,
                super::win_focus::RestoreProgress::Cancelled => {
                    self.pending_output = Some(pending);
                    self.cancel_output(true);
                    return;
                }
                super::win_focus::RestoreProgress::Pending => {}
            }
        }
        if !self.output_current(&pending) {
            self.pending_output = Some(pending);
            self.cancel_output(true);
            return;
        }
        if let Some((serial, result)) = self.output_worker.poll() {
            if serial == pending.serial {
                let Some(ready) = result else {
                    self.pet.set_toast(t(self.pet.lang(), Msg::OutputFailed).to_owned(), 3.0);
                    return;
                };
                pending.ready = Some(ready);
            }
        }
        let Some(ready) = pending.ready.as_ref().filter(|_| pending.focus.is_none()) else {
            self.pending_output = Some(pending);
            return;
        };
        // Single nonblocking lock attempt per tick. Recheck sequence under the
        // lock before emptying it; an intervening user copy cancels this intent.
        let write = unsafe {
            if OpenClipboard(self.hwnd) == 0 {
                self.pending_output = Some(pending);
                return;
            }
            if !self.output_current(&pending) {
                CloseClipboard();
                self.pending_output = Some(pending);
                self.cancel_output(true);
                return;
            }
            write_prepared_image_open(self.hwnd, ready)
        };
        let sequence = write.and_then(|write| write.acknowledge(&mut self.suppress_clip, false));
        let sent = sequence.is_some() && (!pending.paste || pending.target.is_none_or(|target| submit_paste(target, false, sequence).is_ok()));
        self.pet.set_toast(t(self.pet.lang(), if sent { Msg::ToastCopied } else { Msg::OutputFailed }).to_owned(), 2.5);
    }

    /// Records the window to auto-paste into: the foreground window captured at
    /// the moment the panel is *about* to open, before we steal focus. Ignores
    /// null and either of our own windows — the cat window *and* the flyout —
    /// so a hotkey re-press while the flyout is dismissing (core state already
    /// says closed but the window is still shown/foreground), or the tray menu
    /// which foregrounds us before it runs, can never overwrite a good target
    /// with ourselves.
    unsafe fn capture_paste_target(&mut self) {
        if let Some(target) = super::win_focus::PasteTarget::external() {
            self.paste_target = Some(target);
        } else {
            let fg = GetForegroundWindow();
            if fg != self.hwnd && fg != self.flyout_hwnd { self.paste_target = None; }
        }
    }

    // ---- per-frame update --------------------------------------------------

    fn ocr_notice(&mut self, id: u64, message: i18n::ImageTextMessage) {
        if let Some(clip) = self.pet.clips.get(id) {
            self.pet.panel.ocr_status = Some((id, clip.image_generation, message));
        }
        self.pet.set_toast(
            i18n::image_text_message(self.pet.lang(), message).to_owned(),
            4.0,
        );
    }

    fn ocr_key(&mut self, vk: u16) -> bool {
        use i18n::ImageTextMessage::*;
        if !matches!(vk, 0x77 | 0x79)
            || self.pet.workbench.open
            || self.pet.cat_picker.is_some()
            || self.pet.app_manager_open()
            || self.pet.panel.tag_edit.is_some()
        {
            return false;
        }
        let Some(id) = self.pet.panel.selected_id(&self.pet.clips) else {
            return false;
        };
        let Some(clip) = self.pet.clips.get(id) else {
            return false;
        };
        let Some(image) = clip.image.as_ref() else {
            return false;
        };
        if vk == 0x77 {
            if !self.pet.ocr_allowed(clip) {
                self.ocr_notice(id, Restricted);
                return true;
            }
            if self.ocr.is_some() {
                self.pet.set_toast(i18n::image_text_message(self.pet.lang(), Busy).to_owned(), 4.0);
                return true;
            }
            self.ocr = Some(super::win_ocr::Job::start(
                id, clip.image_generation,
                self.pet.capture_epoch.load(std::sync::atomic::Ordering::Acquire),
                image.clone(),
            ));
            self.ocr_notice(id, Busy);
        } else if let Some(text) = self.pet.retained_ocr_text(id, clip.image_generation, crate::clipboard::now_ts()) {
            self.copy_back(ClipPick::recognized_text(text));
        } else {
            self.ocr_notice(id, Missing);
        }
        true
    }

    fn poll_ocr(&mut self) {
        use i18n::ImageTextMessage::*;
        let Some(job) = self.ocr.as_ref() else { return };
        let result = match job.result.try_recv() {
            Ok(value) => value,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(super::win_ocr::Failure::Failed),
        };
        let job = self.ocr.take().unwrap();
        if !self.pet.ocr_request_current(job.id, job.generation, job.epoch, &job.image) {
            if self.pet.panel.ocr_status == Some((job.id, job.generation, Busy)) {
                self.pet.panel.ocr_status = None;
            }
            return;
        }
        use super::win_ocr::Failure;
        let message = match result {
            Ok(text) => {
                if self
                    .pet
                    .clips
                    .set_ocr_text(job.id, job.generation, &job.image, text)
                {
                    Ready
                } else {
                    return;
                }
            }
            Err(Failure::Empty) => Empty,
            Err(Failure::Unavailable) => Unavailable,
            Err(Failure::Failed) => Failed,
        };
        self.ocr_notice(job.id, message);
    }

    /// One frame. Returns true when a completed update requires a relaunch.
    fn tick(&mut self) -> bool {
        unsafe { self.sync_app_manager(); self.poll_hover_bridge(); }
        if let Some(id) = self.pet.take_app_catalog_request() { self.app_catalog.request(id); }
        if let Some((id, result)) = self.app_catalog.poll() { self.pet.receive_app_catalog(id, result); }
        self.poll_captures();
        self.poll_ocr();
        self.poll_output();
        let redraw = self.pet.advance();

        // auto-update: surface a found release / a finished install
        if let Some(v) = update::take_found() {
            self.pet.notify_update(&v);
        }
        match update::poll_install() {
            update::Install::Ready => {
                let (x, y) = self.window_pos();
                self.pet.save_pos(x, y);
                return true;
            }
            update::Install::Failed => self.pet.notify_update_failed(),
            _ => {}
        }

        if self.pet.take_size_changed() {
            unsafe { self.apply_size() };
        }
        if self.pet.should_autosave() {
            let (x, y) = self.window_pos();
            self.pet.save_pos(x, y);
        }
        if self.pet.window_level() != 2 && redraw {
            self.pet.render(&mut self.pm);
            if let Some(bridge) = self.accessibility.as_mut() { bridge.draw_focus(&self.pet, &mut self.pm); }
            self.blit();
        }
        // the caret-anchored flyout paints into its own window (independent of
        // the cat window's visibility); a grip-resize rebuilds its surface
        if redraw && self.pet.flyout_open() {
            if self.pet.take_flyout_resized() {
                unsafe { self.resize_flyout_surface() };
            }
            self.pet.render_flyout(&mut self.fly_pm);
            if let Some(bridge) = self.fly_accessibility.as_mut() { bridge.draw_focus(&self.pet, &mut self.fly_pm); }
            self.flyout_blit(None);
        }
        self.update_accessibility();
        false
    }

    fn poll_captures(&mut self) {
        use super::win_capture::Content;
        // Bound UI work per tick even when a burst finishes together. FIFO
        // snapshots remain valid after later clipboard changes, but not after
        // explicit privacy/history invalidation or their retention deadline.
        for _ in 0..8 {
            let Some(result) = self.capture_worker.poll() else { break };
            let days = self.pet.st.retention_days;
            if result.epoch != self.pet.capture_epoch.load(std::sync::atomic::Ordering::Acquire)
                || !self.pet.st.clip_capture
                || (days > 0 && result.observed_at < crate::clipboard::now_ts().saturating_sub(u64::from(days) * 86_400))
            { continue; }
            match result.content {
                Content::Text(text, rich) => self.pet.on_copy_rich(text, result.source, Some(result.badge), rich),
                Content::Image(image) => self.pet.on_copy_prepared_image(image, result.source, Some(result.badge)),
            }
        }
    }

    // ---- surface / blit ----------------------------------------------------

    fn blit(&mut self) {
        self.blit_at(None);
    }

    /// Pushes the pixmap to the layered window. `move_to` additionally
    /// repositions the (possibly resized) window in the same
    /// UpdateLayeredWindow call — position, size and content change
    /// atomically, so a panel drag can never show a half-updated frame
    /// (the cat would visibly tremble otherwise).
    fn blit_at(&mut self, move_to: Option<(i32, i32)>) {
        unsafe {
            blit_surface(self.hwnd, self.mem_dc, self.bits, &self.pm, self.w, self.h, move_to);
        }
    }

    /// Resizes window + surface to the pet's wanted size (scale or panel
    /// layout changed), shifted by `Pet::take_window_shift` so the cat stays
    /// put on screen, and adjusts focusability: the panel needs keyboard
    /// focus, the plain pet must never steal it. Move + resize + repaint go
    /// out as one atomic `UpdateLayeredWindow` (no flicker during drags).
    /// Only a leave event from a genuinely hovered opaque pixel arms this
    /// bridge. Transparent pixels stay click-through; no idle cursor polling.
    unsafe fn cursor_in_client(&self) -> bool {
        let mut point = cursor_pos();
        let mut client: RECT = std::mem::zeroed();
        ScreenToClient(self.hwnd, &mut point) != 0 && GetClientRect(self.hwnd, &mut client) != 0
            && point.x >= client.left && point.x < client.right
            && point.y >= client.top && point.y < client.bottom
    }
    fn clear_hover_bridge(&mut self) {
        if self.hover_bridge {
            self.hover_bridge = false;
            self.pet.set_hover(false);
            self.pet.clear_cursor();
        }
    }
    unsafe fn poll_hover_bridge(&mut self) {
        if self.hover_bridge && (self.close_requested || self.pet.panel_open()
            || IsWindowVisible(self.hwnd) == 0 || !self.cursor_in_client()) {
            self.clear_hover_bridge();
        }
    }

    /// Settings never retain a pending paste. Transfer foreground from the
    /// flyout to our companion before hiding it, without clipboard output.
    unsafe fn sync_app_manager(&mut self) {
        let open = self.pet.app_manager_open();
        if open && !self.manager_active {
            self.manager_active = true;
            self.cancel_output(false);
            self.paste_target = None;
            self.pet.show_window();
            self.apply_window_level();
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE as isize));
            SetForegroundWindow(self.hwnd);
            SetFocus(self.hwnd);
            if !self.flyout_hwnd.is_null() { ShowWindow(self.flyout_hwnd, SW_HIDE); }
        } else if !open {
            self.manager_active = false;
            self.app_catalog.cancel_pending();
        }
    }

    unsafe fn apply_size(&mut self) {
        self.sync_app_manager();
        self.reconcile_flyout();
        let fit = self.pet.take_fit_panel();
        let (w, h) = self.pet.canvas_size();
        let (dx, dy) = self.pet.take_window_shift();
        let (px, py) = self.window_pos();
        let (mut nx, mut ny) = (px + dx, py + dy);
        // `apply_size` only ever sizes the *cat* window. The flyout lives in
        // its own window, so the cat window is cat-only whenever the panel is a
        // flyout — treat that exactly like "panel closed" here (clamp on
        // screen, keep no-activate). Only the embedded middle-click panel grows
        // the cat window and makes it focusable.
        let embedded = self.pet.embedded_panel_open();
        if !embedded {
            // shrunk back to the cat (closed, or owned by the flyout): keep it
            // reachable. While the *embedded* panel is open the window
            // legitimately extends offscreen (the card can sit anywhere);
            // clamping then would drag the cat along.
            (nx, ny) = clamp_to_screen(nx, ny, w, h);
        }
        if (w, h) != (self.w, self.h) {
            // Delete the DC *before* the DIB: the DIB is still selected into
            // mem_dc (create_surface SelectObject'd it and left it selected for
            // UpdateLayeredWindow). DeleteObject on a selected bitmap fails and
            // leaks the DIBSection + its pixel buffer; DeleteDC deselects it
            // first. Matters most under a grip-resize drag, which recreates the
            // surface many times per second.
            DeleteDC(self.mem_dc);
            DeleteObject(self.dib as _);
            let (dc, dib, bits) = create_surface(w, h);
            self.mem_dc = dc;
            self.dib = dib;
            self.bits = bits;
            self.w = w;
            self.h = h;
            self.pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
        }

        // toggle focusability only on a real open/close transition — a panel
        // drag re-applies the size many times per second. Keyed on the
        // *embedded* panel: the flyout is a separate focusable window, so the
        // cat window must stay no-activate while it's up (and after it closes).
        let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
        let no_activate = ex & WS_EX_NOACTIVATE as isize != 0;
        if embedded && no_activate {
            // The opening gesture has already captured its intended external control.
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex & !(WS_EX_NOACTIVATE as isize));
            // A fast F9 can start the modal loop ahead of this deferred resize.
            // Its disabled owner must not take focus away from the preview EDIT.
            if self.ocr_preview_owner.is_none() {
                SetForegroundWindow(self.hwnd);
                SetFocus(self.hwnd);
            }
        } else if !embedded && !no_activate {
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | WS_EX_NOACTIVATE as isize);
        }

        // remember the position without forcing a disk write per drag step;
        // the throttled autosave (or exit) persists it
        self.pet.st.pos_x = nx;
        self.pet.st.pos_y = ny;
        self.pet.st.has_pos = true;
        self.pet.dirty = true;
        self.pet.render(&mut self.pm);
        self.blit_at(Some((nx, ny)));

        // The embedded panel just opened: if the card landed off the monitor
        // (the pet sits near an edge, or a persisted offset put it offscreen),
        // slide the card — not the cat — back into view and re-apply once.
        // `fit` is already drained, so the recursive call can't loop. (Only an
        // embedded open sets `fit`; the flyout fits itself in its own window.)
        if fit && embedded {
            if let Some((sdx, sdy)) = self.panel_fit_shift(nx, ny) {
                self.pet.shift_panel(sdx, sdy);
                self.apply_size();
            }
        }
    }

    /// Shift (physical pixels) that brings the open panel card fully onto the
    /// work area of the monitor it sits on, or None when it already fits.
    /// `(nx, ny)` is the window's top-left in screen pixels. The card geometry
    /// is already physical (it renders at scale 1.0), so no scale conversion.
    unsafe fn panel_fit_shift(&self, nx: i32, ny: i32) -> Option<(f32, f32)> {
        let l = self.pet.panel.layout();
        let card = card_rect(nx as f32, ny as f32, &l);
        let (dx, dy) = fit_delta(card, monitor_work_rect(self.hwnd)?);
        (dx.abs() >= 0.5 || dy.abs() >= 0.5).then_some((dx, dy))
    }

    /// Applies the persisted window level: 0 = always on top, 1 = normal (can
    /// go behind other windows), 2 = hidden (restored from the tray icon or
    /// the global panel hotkey).
    unsafe fn apply_window_level(&mut self) {
        if self.pet.window_level() == 2 {
            ShowWindow(self.hwnd, SW_HIDE);
        } else {
            let after = if self.pet.window_level() == 0 {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };
            SetWindowPos(self.hwnd, after, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    fn update_tray_tip(&self) {
        unsafe {
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = self.hwnd;
            nid.uID = 1;
            nid.uFlags = NIF_TIP;
            let tip = wz(&self.pet.tooltip());
            let n = tip.len().min(127);
            nid.szTip[..n].copy_from_slice(&tip[..n]);
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    /// A WM_CHAR while the panel is open: search input (UTF-16, possibly a
    /// surrogate pair from the IME).
    fn panel_char_utf16(&mut self, unit: u16) {
        if (0xD800..0xDC00).contains(&unit) {
            self.pending_surrogate = Some(unit);
            return;
        }
        let c = if (0xDC00..0xE000).contains(&unit) {
            let Some(high) = self.pending_surrogate.take() else {
                return;
            };
            let cp = 0x10000 + (((high as u32 - 0xD800) << 10) | (unit as u32 - 0xDC00));
            char::from_u32(cp)
        } else {
            self.pending_surrogate = None;
            char::from_u32(unit as u32)
        };
        if let Some(c) = c {
            let bridge = if self.pet.flyout_open() { &mut self.fly_accessibility } else { &mut self.accessibility };
            if let Some(bridge) = bridge.as_mut() {
                let (handled, command) = bridge.character(&self.pet, c);
                if let Some(command) = command { self.pet.apply_accessibility_command(command); }
                if handled { return; }
            }
            self.pet.panel_char(c);
        }
    }

    // ---- caret-anchored flyout window --------------------------------------

    /// Top-left of the flyout window in screen pixels.
    fn flyout_pos(&self) -> (i32, i32) {
        hwnd_top_left(self.flyout_hwnd)
    }

    /// Rebuilds the flyout surface to the current [`Pet::flyout_size`] (after a
    /// grip-resize or before a fresh open). No-op when the size is unchanged.
    unsafe fn resize_flyout_surface(&mut self) {
        let (w, h) = self.pet.flyout_size();
        if (w, h) == (self.fly_w, self.fly_h) {
            return;
        }
        // Delete the DC before the DIB — the DIB is still selected into
        // fly_mem_dc, so DeleteObject would fail and leak it (see apply_size).
        DeleteDC(self.fly_mem_dc);
        DeleteObject(self.fly_dib as _);
        let (dc, dib, bits) = create_surface(w, h);
        self.fly_mem_dc = dc;
        self.fly_dib = dib;
        self.fly_bits = bits;
        self.fly_w = w;
        self.fly_h = h;
        self.fly_pm = tiny_skia::Pixmap::new(w as u32, h as u32).unwrap();
    }

    fn flyout_blit(&mut self, move_to: Option<(i32, i32)>) {
        unsafe {
            blit_surface(
                self.flyout_hwnd,
                self.fly_mem_dc,
                self.fly_bits,
                &self.fly_pm,
                self.fly_w,
                self.fly_h,
                move_to,
            );
        }
    }

    /// Window top-left so the card lands at `(ax, ay)` (the caret/cursor),
    /// slid onto the monitor work area so it never opens off-screen. The card
    /// sits at `(card_x, card_y)` inside the flyout canvas, so the window
    /// origin is the anchor minus that inset.
    unsafe fn flyout_place(&self, ax: i32, ay: i32) -> (i32, i32) {
        let l = self.pet.panel.layout_standalone();
        let mut wx = ax - l.card_x.round() as i32;
        let mut wy = ay - l.card_y.round() as i32;
        let card = card_rect(wx as f32, wy as f32, &l);
        if let Some(work) = monitor_work_rect(self.flyout_hwnd) {
            let (dx, dy) = fit_delta(card, work);
            wx += dx.round() as i32;
            wy += dy.round() as i32;
        }
        (wx, wy)
    }

    /// Shows the flyout at its anchor (caret, else mouse cursor), takes
    /// keyboard focus for the search box, and paints the panel.
    unsafe fn show_flyout(&mut self) {
        self.resize_flyout_surface();
        let (ax, ay) = self.flyout_anchor.unwrap_or_else(|| {
            let p = cursor_pos();
            (p.x, p.y)
        });
        // Park the (still-hidden) window at the rough anchor first so the
        // monitor_work_rect inside flyout_place resolves the *anchor's*
        // monitor — not wherever the window last sat — before fitting.
        let l = self.pet.panel.layout_standalone();
        SetWindowPos(
            self.flyout_hwnd,
            null_mut(),
            ax - l.card_x.round() as i32,
            ay - l.card_y.round() as i32,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let pos = self.flyout_place(ax, ay);
        self.pet.render_flyout(&mut self.fly_pm);
        self.flyout_blit(Some(pos));
        ShowWindow(self.flyout_hwnd, SW_SHOW);
        SetForegroundWindow(self.flyout_hwnd);
        SetFocus(self.flyout_hwnd);
    }

    /// Retire an unowned surface explicitly; focus-loss may be reentrant and skipped.
    unsafe fn reconcile_flyout(&mut self) -> bool {
        super::flyout::dispatch(self.pet.flyout_open(), || {
            if IsWindowVisible(self.flyout_hwnd) != 0 {
                self.fly_move = false;
                self.panel_drag = false;
                ShowWindow(self.flyout_hwnd, SW_HIDE);
            }
        }, || ()).is_some()
    }

    /// Hides the flyout window and clears core flyout state. Safe to call
    /// re-entrantly (a WM_KILLFOCUS fired by the hide is skipped by the
    /// `with_app` borrow guard).
    unsafe fn hide_flyout(&mut self) {
        ShowWindow(self.flyout_hwnd, SW_HIDE);
        if self.pet.flyout_open() {
            self.pet.close_flyout();
        }
    }

    /// Runs after a flyout click/key. Paste **first**, then hide: `copy_back`
    /// must hand the foreground back to the source app while this flyout still
    /// owns it. A process that owns the foreground may pass it to another
    /// window, but `ShowWindow(SW_HIDE)` on the *foreground* window
    /// asynchronously reassigns the foreground to an arbitrary Z-order
    /// neighbour first — after which `SetForegroundWindow(target)` is refused by
    /// the foreground lock and the Ctrl+V lands nowhere (the intermittent
    /// "copied but didn't paste"; see LNR-0008). Hiding the now-*background*
    /// flyout afterwards can't steal the foreground back, and the re-entrant
    /// `WM_KILLFOCUS` is already a no-op (`flyout_open()` is false by now, and
    /// the `with_app` borrow guard holds). The `!flyout_open()` guard stays so
    /// an auto-close-off flyout keeps its window up for the next pick — there
    /// `copy_back` legitimately moves the foreground to the target off the
    /// still-visible flyout (pre-existing, not a regression of the reorder).
    unsafe fn after_flyout_action(&mut self, pick: Option<ClipPick>) {
        if self.pet.app_manager_open() { self.sync_app_manager(); self.apply_size(); return; }
        if let Some(pick) = pick {
            self.copy_back(pick);
        }
        if !self.pet.flyout_open() {
            ShowWindow(self.flyout_hwnd, SW_HIDE);
        }
    }

    unsafe fn flyout_lbutton_down(&mut self, lp: LPARAM) {
        let (cx, cy) = self.client_xy(lp);
        if let Some(bridge) = self.fly_accessibility.as_mut() { bridge.pointer(&self.pet, cx, cy); }
        if self.pet.panel_drag_start(cx, cy) {
            match self.pet.panel_drag_kind() {
                Some(PanelDrag::Move) => {
                    self.fly_move = true;
                    self.drag_cursor = cursor_pos();
                    self.drag_win = self.flyout_pos();
                }
                Some(PanelDrag::Resize) => {
                    self.panel_drag = true;
                    self.drag_cursor = cursor_pos();
                }
                None => {}
            }
            SetCapture(self.flyout_hwnd);
            return;
        }
        if self.pet.panel_hit(cx, cy) {
            let pick = self.pet.panel_click(cx, cy);
            self.after_flyout_action(pick);
        }
        // a click in the thin margin around the card is ignored; a click
        // outside the window drops focus -> WM_KILLFOCUS closes the flyout
    }

    unsafe fn flyout_mouse_move(&mut self, lp: LPARAM) {
        let (cx, cy) = self.client_xy(lp);
        self.pet.set_cursor(cx, cy);
        if self.fly_move {
            let pt = cursor_pos();
            let (dx, dy) = (pt.x - self.drag_cursor.x, pt.y - self.drag_cursor.y);
            if dx != 0 || dy != 0 {
                SetWindowPos(
                    self.flyout_hwnd,
                    null_mut(),
                    self.drag_win.0 + dx,
                    self.drag_win.1 + dy,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        } else if self.panel_drag {
            // grip resize: feed screen-pixel deltas as panel units; the tick
            // rebuilds the surface (flyout_resized) and re-blits at the new size
            self.panel_drag_step();
        }
    }

    /// Card drag (header move / grip resize): feeds the screen-pixel cursor
    /// delta to `Pet::panel_drag_update` and re-bases `drag_cursor`. Shared by
    /// the cat window's `WM_MOUSEMOVE` and the flyout's grip-resize branch.
    unsafe fn panel_drag_step(&mut self) {
        let pt = cursor_pos();
        let (dx, dy) = (pt.x - self.drag_cursor.x, pt.y - self.drag_cursor.y);
        if dx != 0 || dy != 0 {
            self.pet.panel_drag_update(dx as f32, dy as f32);
            self.drag_cursor = pt;
        }
    }

    /// Starts a card drag (header move / grip resize) on the cat window:
    /// arms the drag flag, re-bases the cursor and captures the mouse.
    /// Shared by `WM_LBUTTONDOWN` and `WM_LBUTTONDBLCLK` (a fast second
    /// header/grip drag can arrive as a double-click).
    unsafe fn begin_panel_drag(&mut self, hwnd: HWND) {
        self.panel_drag = true;
        self.drag_cursor = cursor_pos();
        SetCapture(hwnd);
    }

    fn flyout_lbutton_up(&mut self) {
        if self.fly_move || self.panel_drag {
            self.fly_move = false;
            self.panel_drag = false;
            self.pet.panel_drag_end();
            unsafe { ReleaseCapture() };
        }
    }

    /// Forwards a navigation key to the panel and reconciles the window
    /// (hide on close, paste on pick).
    unsafe fn flyout_nav(&mut self, key: NavKey) {
        let pick = self.pet.panel_nav(key);
        self.after_flyout_action(pick);
    }
}

// ---- surface ----------------------------------------------------------------

/// Pushes `pm` (tiny-skia premultiplied RGBA) to a layered `hwnd` through its
/// memory DC, converting to the premultiplied BGRA `UpdateLayeredWindow`
/// wants. `move_to` repositions the (possibly resized) window in the same
/// call, so position, size and content change atomically (no half-updated
/// frame during a drag). Shared by the cat window and the flyout window.
unsafe fn blit_surface(
    hwnd: HWND,
    mem_dc: HDC,
    bits: *mut u8,
    pm: &tiny_skia::Pixmap,
    w: i32,
    h: i32,
    move_to: Option<(i32, i32)>,
) {
    let data = pm.data();
    let len = (w * h * 4) as usize;
    let dst = std::slice::from_raw_parts_mut(bits, len);
    for (d, s) in dst.chunks_exact_mut(4).zip(data.chunks_exact(4)) {
        d[0] = s[2];
        d[1] = s[1];
        d[2] = s[0];
        d[3] = s[3];
    }
    let screen = GetDC(null_mut());
    let size = SIZE { cx: w, cy: h };
    let src = POINT { x: 0, y: 0 };
    let dst_pt = move_to.map(|(x, y)| POINT { x, y });
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    UpdateLayeredWindow(
        hwnd,
        screen,
        dst_pt.as_ref().map_or(null(), |p| p),
        &size,
        mem_dc,
        &src,
        0,
        &blend,
        ULW_ALPHA,
    );
    ReleaseDC(null_mut(), screen);
}

unsafe fn create_surface(w: i32, h: i32) -> (HDC, HBITMAP, *mut u8) {
    let screen = GetDC(null_mut());
    let dc = CreateCompatibleDC(screen);
    ReleaseDC(null_mut(), screen);
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h; // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut c_void = null_mut();
    let dib = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    SelectObject(dc, dib as _);
    (dc, dib, bits as *mut u8)
}

unsafe fn make_icon() -> HICON {
    let mut pm = tiny_skia::Pixmap::new(32, 32).unwrap();
    render::draw_icon(&mut pm);
    let screen = GetDC(null_mut());
    let dc = CreateCompatibleDC(screen);
    ReleaseDC(null_mut(), screen);
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = 32;
    bmi.bmiHeader.biHeight = -32;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;
    let mut bits: *mut c_void = null_mut();
    let dib = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if !bits.is_null() {
        let dst = std::slice::from_raw_parts_mut(bits as *mut u8, 32 * 32 * 4);
        for (d, s) in dst.chunks_exact_mut(4).zip(pm.data().chunks_exact(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = s[3];
        }
    }
    let mask = CreateBitmap(32, 32, 1, 1, null());
    let ii = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask,
        hbmColor: dib,
    };
    let icon = CreateIconIndirect(&ii);
    DeleteObject(dib as _);
    DeleteObject(mask as _);
    DeleteDC(dc);
    icon
}

// ---- clipboard --------------------------------------------------------------

/// The registered clipboard format ids for CF_HTML / CF_RTF (ADR-0014).
/// `RegisterClipboardFormatW` returns the same atom for a given name for the
/// life of the session, so we cache them after the first call.
fn clip_atoms() -> (u32, u32) {
    use std::sync::OnceLock;
    static ATOMS: OnceLock<(u32, u32)> = OnceLock::new();
    *ATOMS.get_or_init(|| unsafe {
        (
            RegisterClipboardFormatW(wz("HTML Format").as_ptr()),
            RegisterClipboardFormatW(wz("Rich Text Format").as_ptr()),
        )
    })
}

/// Trailing-NUL trim: CF_HTML/CF_RTF blobs are NUL-terminated and `GlobalSize`
/// reports the (possibly padded) allocation, not the data length.
fn trim_nul(mut b: Vec<u8>) -> Vec<u8> {
    while b.last() == Some(&0) {
        b.pop();
    }
    b
}

/// Reads CF_UNICODETEXT from an already-open clipboard.
unsafe fn read_unicode_open() -> Option<String> {
    let h = GetClipboardData(CF_UNICODETEXT);
    if h.is_null() {
        return None;
    }
    if GlobalSize(h) > crate::clipboard::MAX_TEXT * 2 + 2 { return None; }
    let p = GlobalLock(h) as *const u16;
    if p.is_null() {
        return None;
    }
    let max = GlobalSize(h) / 2;
    let mut len = 0usize;
    while len < max && *p.add(len) != 0 {
        len += 1;
    }
    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, len));
    GlobalUnlock(h);
    Some(s)
}

/// Reads a raw clipboard-format blob from an already-open clipboard.
unsafe fn read_format_bytes(fmt: u32) -> Option<Vec<u8>> {
    if fmt == 0 {
        return None;
    }
    let h = GetClipboardData(fmt);
    if h.is_null() {
        return None;
    }
    let n = GlobalSize(h);
    if n > crate::clipboard::MAX_RICH { return None; }
    let p = GlobalLock(h) as *const u8;
    if p.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(p, n).to_vec();
    GlobalUnlock(h);
    Some(trim_nul(bytes))
}

/// A busy notification must preserve both the clipboard sequence and capture
/// epoch for the next UI tick. A successful open handles this notification,
/// including private, unsupported and self-written contents.
fn poll_capture_lock<T>(request: (u32, u64), open: impl FnOnce() -> bool,
    read_and_close: impl FnOnce() -> Option<T>) -> (Option<(u32, u64)>, Option<T>) {
    if open() { (None, read_and_close()) } else { (Some(request), None) }
}

/// SAFETY: the caller opened the clipboard on this thread. This function
/// closes it before returning. Clipboard-owned handles are never freed here.
unsafe fn read_open_clipboard_snapshot(expected: Option<u32>, skip_open: impl FnOnce() -> bool,
    reserve: impl FnOnce(usize) -> bool) -> (Option<super::win_privacy::ClipboardIdentity>, Option<super::win_capture::Snapshot>) {
    use super::win_capture::{ImageBytes, Snapshot};
    // A notification can become stale before acquisition. Never acknowledge
    // unread content belonging to the newer writer.
    if expected.is_some_and(|seq| seq != GetClipboardSequenceNumber()) {
        CloseClipboard();
        return (None, None);
    }
    let mut capacity_busy = false;
    let content = (|| {
    let (cf_html, cf_rtf) = clip_atoms();
    if skip_open() || super::win_privacy::marked_open() {
        return None;
    }
    // Resolve sizes first, under the same clipboard lock. Saturation must not
    // repeatedly allocate/copy large blobs on every UI retry.
    let blobs: Vec<_> = [(png_atom(), MAX_IMAGE_BYTES), (17, 64 * 1024 * 1024 + 4096),
        (8, 64 * 1024 * 1024 + 4096)].into_iter()
        .filter_map(|(format, limit)| blob_handle_open(format, limit).map(|(handle, size)| (format, handle, size)))
        .collect();
    let bytes = blobs.iter().map(|(_, _, size)| size).sum::<usize>()
        + super::win_capture::TEXT_ALLOWANCE
        + if blobs.is_empty() { 0 } else { super::win_capture::IMAGE_OUTPUT_ALLOWANCE };
    if !reserve(bytes) { capacity_busy = true; return None; }
    let images = blobs.into_iter().filter_map(|(format, handle, size)| {
        copy_blob_open(handle, size).map(|bytes| if format == png_atom() {
            ImageBytes::Png(bytes)
        } else { ImageBytes::Dib(bytes) })
    }).collect::<Vec<_>>();
    let text = read_unicode_open();
    let formats = text.as_ref().and_then(|_| {
        let html = read_format_bytes(cf_html).and_then(|b| String::from_utf8(b).ok());
        let rtf_b64 = read_format_bytes(cf_rtf).map(|b| b64_encode(&b));
        let f = RichFormats { html, rtf_b64 };
        (!f.is_empty()).then_some(f)
    });
    if images.is_empty() && text.is_none() { return None; }
    Some(Snapshot { images, text: text.map(|t| (t, formats)) })
    })();
    // Delayed format materialization can itself advance the sequence. Commit
    // the finalized identity under the same lock, never a later foreground.
    let identity = super::win_privacy::ClipboardIdentity::current_open();
    CloseClipboard();
    ((!capacity_busy).then_some(identity), content)
}

#[cfg(test)]
unsafe fn read_open_clipboard_content(skip_open: impl FnOnce() -> bool) -> Option<CapturedClip> {
    read_open_clipboard_snapshot(None, skip_open, |_| true).1?.decode().map(|content| match content {
        super::win_capture::Content::Text(text, rich) => CapturedClip::Text(text, rich),
        super::win_capture::Content::Image(image) => CapturedClip::Image(image.into_parts().0),
    })
}

#[cfg(test)]
enum CapturedClip {
    Text(String, Option<RichFormats>),
    Image(ClipImage),
}

fn png_atom() -> u32 {
    static ATOM: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ATOM.get_or_init(|| unsafe { RegisterClipboardFormatW(wz("PNG").as_ptr()) })
}

/// SAFETY: clipboard is open; GlobalSize bounds the copy and handles remain
/// owned by Windows. Binary payloads must not be NUL-trimmed.
unsafe fn blob_handle_open(format: u32, limit: usize) -> Option<(windows_sys::Win32::Foundation::HANDLE, usize)> {
    if format == 0 || windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable(format) == 0 { return None; }
    let handle = GetClipboardData(format);
    if handle.is_null() { return None; }
    let size = GlobalSize(handle);
    if size == 0 || size > limit { return None; }
    Some((handle, size))
}

unsafe fn copy_blob_open(handle: windows_sys::Win32::Foundation::HANDLE, size: usize) -> Option<Vec<u8>> {
    let ptr = GlobalLock(handle) as *const u8;
    if ptr.is_null() { return None; }
    let bytes = std::slice::from_raw_parts(ptr, size).to_vec();
    GlobalUnlock(handle);
    Some(bytes)
}

/// Prepare validated data before emptying the clipboard. PNG preserves alpha;
/// CF_DIB supplies a broadly compatible bitmap fallback (including Paint).
#[cfg(test)]
unsafe fn set_clipboard_image(hwnd: HWND, image: &ClipImage) -> Option<super::win_privacy::WriteReceipt> {
    let dib = image.to_dib()?;
    let png = b64_decode(&image.png_b64)?;
    for attempt in 0..5 {
        if attempt > 0 { Sleep(15); }
        if OpenClipboard(hwnd) == 0 { continue; }
        if EmptyClipboard() == 0 { CloseClipboard(); return None; }
        let dib_ok = write_format(8, &dib);
        let atom = png_atom();
        let png_ok = atom != 0 && write_format(atom, &png);
        return super::win_privacy::close_write(hwnd, super::win_privacy::image_write_completeness(dib_ok, png_ok));
    }
    None
}

/// Caller holds the clipboard after validating the still-current output intent.
unsafe fn write_prepared_image_open(hwnd: HWND, image: &super::win_output::Prepared) -> Option<super::win_privacy::WriteReceipt> {
    if EmptyClipboard() == 0 { CloseClipboard(); return None; }
    let dib_ok = write_format(8, &image.dib);
    let atom = png_atom();
    let png_ok = atom != 0 && write_format(atom, &image.png);
    super::win_privacy::close_write(hwnd, super::win_privacy::image_write_completeness(dib_ok, png_ok))
}

/// Replaces the clipboard with `text` (CF_UNICODETEXT, always), plus the
/// original CF_HTML / CF_RTF when `!plain_only` and present (ADR-0014). One
/// OpenClipboard for all formats. Verify the final sequence and owner after
/// the writing CloseClipboard, for exact self-copy suppression.
unsafe fn set_clipboard_rich(
    hwnd: HWND,
    text: &str,
    formats: Option<&RichFormats>,
    plain_only: bool,
) -> Option<super::win_privacy::WriteReceipt> {
    super::win_privacy::write_text(hwnd, text, if plain_only { None } else { formats })
}

pub(super) unsafe fn badge_for_source(
    icon_cache: &mut std::collections::HashMap<String, Option<(u32, Vec<u8>)>>,
    path: Option<&str>, source: Option<&str>,
) -> Badge {
    let mut badge = Badge::from_source(source);
    let Some(path) = path else { return badge };
    let icon = icon_cache
        .entry(path.to_owned())
        .or_insert_with(|| extract_icon_rgba(path));
    if let Some((size, rgba)) = icon {
        badge.set_icon_rgba(*size, rgba);
    }
    badge
}

/// Extracts the exe's small icon as straight-alpha RGBA pixels.
unsafe fn extract_icon_rgba(path: &str) -> Option<(u32, Vec<u8>)> {
    let wide = wz(path);
    let mut small: HICON = null_mut();
    let n = ExtractIconExW(wide.as_ptr(), 0, null_mut(), &mut small, 1);
    if n == 0 || small.is_null() {
        return None;
    }
    let rgba = icon_to_rgba(small);
    DestroyIcon(small);
    rgba
}

/// HICON -> (size, straight RGBA). Uses GetIconInfo + GetDIBits; icons
/// without an alpha channel fall back to the AND mask.
/// SAFETY: all GDI objects created here (the ICONINFO bitmaps) are deleted
/// before returning; buffers are sized from the queried bitmap dimensions.
unsafe fn icon_to_rgba(icon: HICON) -> Option<(u32, Vec<u8>)> {
    let mut ii: ICONINFO = std::mem::zeroed();
    if GetIconInfo(icon, &mut ii) == 0 {
        return None;
    }
    // Always delete both bitmaps on every path.
    struct Guard(HBITMAP, HBITMAP);
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe {
                if !self.0.is_null() {
                    DeleteObject(self.0 as _);
                }
                if !self.1.is_null() {
                    DeleteObject(self.1 as _);
                }
            }
        }
    }
    let guard = Guard(ii.hbmColor, ii.hbmMask);
    if ii.hbmColor.is_null() {
        return None; // monochrome icon: let the letter badge handle it
    }
    let mut bm: BITMAP = std::mem::zeroed();
    if GetObjectW(
        ii.hbmColor as _,
        std::mem::size_of::<BITMAP>() as i32,
        &mut bm as *mut _ as *mut c_void,
    ) == 0
    {
        return None;
    }
    let (w, h) = (bm.bmWidth, bm.bmHeight);
    if !(8..=256).contains(&w) || !(8..=256).contains(&h) {
        return None;
    }

    let screen = GetDC(null_mut());
    let mut bmi: BITMAPINFO = std::mem::zeroed();
    bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
    bmi.bmiHeader.biWidth = w;
    bmi.bmiHeader.biHeight = -h; // top-down
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB;

    let count = (w * h) as usize;
    let mut color = vec![0u8; count * 4];
    let got = GetDIBits(
        screen,
        ii.hbmColor,
        0,
        h as u32,
        color.as_mut_ptr() as *mut c_void,
        &mut bmi,
        DIB_RGB_COLORS,
    );
    let mut mask = vec![0u8; count * 4];
    let mut bmi2 = bmi;
    let got_mask = if ii.hbmMask.is_null() {
        0
    } else {
        GetDIBits(
            screen,
            ii.hbmMask,
            0,
            h as u32,
            mask.as_mut_ptr() as *mut c_void,
            &mut bmi2,
            DIB_RGB_COLORS,
        )
    };
    ReleaseDC(null_mut(), screen);
    drop(guard);
    if got == 0 {
        return None;
    }

    let has_alpha = color.chunks_exact(4).any(|p| p[3] != 0);
    let mut rgba = Vec::with_capacity(count * 4);
    for i in 0..count {
        let p = &color[i * 4..i * 4 + 4];
        let a = if has_alpha {
            p[3]
        } else if got_mask != 0 {
            // AND mask: white = transparent, black = opaque
            if mask[i * 4] == 0 {
                255
            } else {
                0
            }
        } else {
            255
        };
        rgba.extend_from_slice(&[p[2], p[1], p[0], a]); // BGRA -> RGBA
    }
    Some((w as u32, rgba))
}

// ---- panel hotkey -------------------------------------------------------------

/// Registers `hk` as the global panel hotkey. Best-effort: returns false on
/// a clash with another app's registration (or a combo Windows reserves).
unsafe fn register_hotkey(hwnd: HWND, hk: &Hotkey) -> bool {
    let mut mods = MOD_NOREPEAT;
    if hk.win {
        mods |= MOD_WIN;
    }
    if hk.ctrl {
        mods |= MOD_CONTROL;
    }
    if hk.shift {
        mods |= MOD_SHIFT;
    }
    if hk.alt {
        mods |= MOD_ALT;
    }
    // A-Z / 0-9 virtual-key codes equal their ASCII uppercase values
    RegisterHotKey(hwnd, HOTKEY_ID, mods, hk.key as u32) != 0
}

/// Outcome of trying to register the global panel hotkey.
enum HotkeyReg {
    /// The configured chord registered; carries its display label.
    Configured(String),
    /// The configured chord was unavailable (a clash, or a combo Windows
    /// reserves like Win+Shift+V); the Ctrl+Shift+V fallback registered
    /// instead. Carries the wanted and the used display labels.
    Fallback { wanted: String, used: String },
    /// Nothing registered (tray/middle-click still open the panel).
    None,
}

impl HotkeyReg {
    /// Display label of whichever chord stuck (empty when none did).
    fn label(&self) -> String {
        match self {
            HotkeyReg::Configured(s) | HotkeyReg::Fallback { used: s, .. } => s.clone(),
            HotkeyReg::None => String::new(),
        }
    }
}

/// Tries the configured hotkey, then the Ctrl+Shift+V fallback, reporting
/// which one stuck so the caller can flag a silent fallback to the user.
unsafe fn register_panel_hotkey(hwnd: HWND, spec: &str) -> HotkeyReg {
    let configured = Hotkey::from_spec(spec);
    if register_hotkey(hwnd, &configured) {
        return HotkeyReg::Configured(configured.display());
    }
    let fallback = Hotkey::from_spec(hotkey::FALLBACK);
    if fallback != configured && register_hotkey(hwnd, &fallback) {
        return HotkeyReg::Fallback {
            wanted: configured.display(),
            used: fallback.display(),
        };
    }
    HotkeyReg::None
}

#[derive(Debug, PartialEq, Eq)]
enum DispatchFailure {
    FocusChanged { current: Option<super::win_focus::PasteTarget> },
    ClipboardChanged { expected: Option<u32>, actual: u32 },
    InputRejected { inserted: u32, last_error: Option<u32> },
}

fn submit_paste(
    target: super::win_focus::PasteTarget,
    restore_panel_target: bool,
    sequence: Option<u32>,
) -> Result<(), DispatchFailure> {
    if restore_panel_target && !target.restore() {
        return Err(DispatchFailure::FocusChanged { current: super::win_focus::PasteTarget::external() });
    }
    let current = super::win_focus::PasteTarget::external();
    if current != Some(target) {
        return Err(DispatchFailure::FocusChanged { current });
    }
    // SAFETY: both identities are checked directly before submitting input.
    let actual = unsafe { GetClipboardSequenceNumber() };
    if Some(actual) != sequence {
        return Err(DispatchFailure::ClipboardChanged { expected: sequence, actual });
    }
    unsafe { send_ctrl_v() }
}

/// Synthesizes a Ctrl+V keystroke into the foreground window (auto-paste).
///
/// The panel hotkey (default Win+Shift+V, and the clash fallback Ctrl+Shift+V)
/// holds **Shift** when it fires, so a fast pick can leave Shift physically down
/// and turn the injected Ctrl+V into Ctrl+Shift+V — paste-special or an unbound
/// no-op in many apps, i.e. "copied but didn't paste." So we release both sides
/// of Shift and Alt first, letting the app evaluate a clean Ctrl+V. We release
/// the *explicit* L/R virtual keys because `MOD_SHIFT`/`MOD_ALT` accept either
/// side and a generic `VK_SHIFT`/`VK_MENU` up maps to the left scancode, missing
/// a held right key; a key-up for a key that isn't down is a harmless no-op. Win
/// is deliberately left alone — a lone synthetic Win up can pop the Start menu.
///
/// Output-only: we synthesize keystrokes and never read key state, so this does
/// not touch the input-privacy guarantee (golden rule 1). Modifiers are released
/// up-front and Ctrl in reverse at the end.
unsafe fn send_ctrl_v() -> Result<(), DispatchFailure> {
    let mut inputs: [INPUT; 8] = std::mem::zeroed();
    for inp in &mut inputs {
        inp.r#type = INPUT_KEYBOARD;
    }
    const VK_LSHIFT: u16 = 0xA0;
    const VK_RSHIFT: u16 = 0xA1;
    const VK_LMENU: u16 = 0xA4;
    const VK_RMENU: u16 = 0xA5;
    const VK_V: u16 = 0x56;
    // Neutralize any modifier still held from the hotkey chord.
    inputs[0].Anonymous.ki.wVk = VK_LSHIFT;
    inputs[1].Anonymous.ki.wVk = VK_RSHIFT;
    inputs[2].Anonymous.ki.wVk = VK_LMENU;
    inputs[3].Anonymous.ki.wVk = VK_RMENU;
    for inp in &mut inputs[0..4] {
        inp.Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
    }
    inputs[4].Anonymous.ki.wVk = VK_CONTROL; // Ctrl down
    inputs[5].Anonymous.ki.wVk = VK_V; // V down
    inputs[6].Anonymous.ki.wVk = VK_V; // V up
    inputs[6].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
    inputs[7].Anonymous.ki.wVk = VK_CONTROL; // Ctrl up
    inputs[7].Anonymous.ki.dwFlags = KEYEVENTF_KEYUP;
    SetLastError(0);
    let inserted = SendInput(
        inputs.len() as u32,
        inputs.as_ptr(),
        std::mem::size_of::<INPUT>() as i32,
    );
    if inserted == inputs.len() as u32 { Ok(()) } else {
        // SendInput documents extended error only for zero insertions. UIPI
        // cannot be identified from the returned count or last-error value.
        let last_error = (inserted == 0).then(|| GetLastError());
        Err(DispatchFailure::InputRejected { inserted, last_error })
    }
}

// ---- tray ----------------------------------------------------------------------

unsafe fn tray_add(hwnd: HWND, icon: HICON) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = icon;
    let tip = wz("ClipCat");
    nid.szTip[..tip.len()].copy_from_slice(&tip);
    Shell_NotifyIconW(NIM_ADD, &nid);
}

unsafe fn tray_remove(hwnd: HWND) {
    let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    Shell_NotifyIconW(NIM_DELETE, &nid);
}

// ---- autostart (HKCU Run key) ----------------------------------------------------

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE: &str = "ClipCat";
const RUN_VALUE_LEGACY: &str = "DeskCat";

unsafe fn autostart_enabled() -> bool {
    let mut hkey: HKEY = null_mut();
    let key = wz(RUN_KEY);
    if RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_QUERY_VALUE, &mut hkey) != 0 {
        return false;
    }
    let val = wz(RUN_VALUE);
    let ok = RegQueryValueExW(hkey, val.as_ptr(), null_mut(), null_mut(), null_mut(), null_mut())
        == 0;
    RegCloseKey(hkey);
    ok
}

unsafe fn set_autostart(on: bool) {
    let mut hkey: HKEY = null_mut();
    let key = wz(RUN_KEY);
    if RegOpenKeyExW(HKEY_CURRENT_USER, key.as_ptr(), 0, KEY_SET_VALUE, &mut hkey) != 0 {
        return;
    }
    let val = wz(RUN_VALUE);
    if on {
        if let Ok(exe) = std::env::current_exe() {
            let path = wz(&format!("\"{}\"", exe.display()));
            RegSetValueExW(
                hkey,
                val.as_ptr(),
                0,
                REG_SZ,
                path.as_ptr() as *const u8,
                (path.len() * 2) as u32,
            );
        }
    } else {
        RegDeleteValueW(hkey, val.as_ptr());
    }
    RegCloseKey(hkey);
}

/// Pre-2.0 installs registered autostart as "DeskCat"; carry it over once.
unsafe fn migrate_autostart() {
    let mut hkey: HKEY = null_mut();
    let key = wz(RUN_KEY);
    if RegOpenKeyExW(
        HKEY_CURRENT_USER,
        key.as_ptr(),
        0,
        KEY_QUERY_VALUE | KEY_SET_VALUE,
        &mut hkey,
    ) != 0
    {
        return;
    }
    let legacy = wz(RUN_VALUE_LEGACY);
    let had_legacy =
        RegQueryValueExW(hkey, legacy.as_ptr(), null_mut(), null_mut(), null_mut(), null_mut())
            == 0;
    if had_legacy {
        RegDeleteValueW(hkey, legacy.as_ptr());
    }
    RegCloseKey(hkey);
    if had_legacy {
        set_autostart(true);
    }
}

// ---- context menu -----------------------------------------------------------------

const CMD_RETAIN: usize = 60;
const CMD_SOURCE: usize = 100;
struct MenuSnapshot {
    sources: Vec<(String, bool)>,
    retention: u16,
    locked: bool,
    scale_idx: usize,
    sound: u8,
    window_level: u8,
    autostart: bool,
    lang: Lang,
    capture: bool,
    autoclose: bool,
    paste_on_select: bool,
    panel_open: bool,
    hotkey_label: String,
    auto_update: bool,
    /// Newer release the user can install, when the checker found one.
    update: Option<String>,
}

/// Builds a popup submenu of mutually-exclusive `items`, each checked iff its
/// index equals `selected` and firing `cmd0 + index`, and appends it to
/// `menu` under `label`. Shared by the size/sound/window-level submenus,
/// which differ only in their item list, selection and command base.
unsafe fn radio_submenu(menu: HMENU, lang: Lang, items: &[Msg], selected: usize, cmd0: usize, label: Msg) {
    let chk = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };
    let sub = CreatePopupMenu();
    for (i, name) in items.iter().enumerate() {
        AppendMenuW(sub, MF_STRING | chk(selected == i), cmd0 + i, wz(t(lang, *name)).as_ptr());
    }
    AppendMenuW(menu, MF_POPUP, sub as usize, wz(t(lang, label)).as_ptr());
}

unsafe fn create_context_menu(ms: &MenuSnapshot) -> HMENU {
    let menu = CreatePopupMenu();
    let lang = ms.lang;

    let chk = |on: bool| if on { MF_CHECKED } else { MF_UNCHECKED };

    // a found update goes on top, where it can't be missed
    if let Some(ver) = ms.update.as_ref().filter(|_| !cfg!(feature = "store")) {
        AppendMenuW(
            menu,
            MF_STRING,
            CMD_UPDATE,
            wz(&i18n::menu_update(lang, ver)).as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
    }

    AppendMenuW(menu, MF_STRING, CMD_APP_MANAGER, wz(t(lang, Msg::MenuAppCapture)).as_ptr());
    AppendMenuW(
        menu,
        MF_STRING | chk(ms.panel_open),
        CMD_PANEL,
        wz(&i18n::menu_clipboard(lang, &ms.hotkey_label)).as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING | chk(!ms.capture),
        CMD_CAPTURE,
        wz(t(lang, Msg::MenuCapturePause)).as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING | chk(ms.autoclose),
        CMD_AUTOCLOSE,
        wz(t(lang, Msg::MenuAutoClose)).as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING | chk(ms.paste_on_select),
        CMD_PASTEONSELECT,
        wz(t(lang, Msg::MenuPasteOnSelect)).as_ptr(),
    );
    let retention = CreatePopupMenu();
    for (i, days) in [0, 1, 7, 30].into_iter().enumerate() {
        AppendMenuW(retention, MF_STRING | chk(ms.retention == days), CMD_RETAIN + i,
            wz(&i18n::retention_label(lang, days)).as_ptr());
    }
    AppendMenuW(menu, MF_POPUP, retention as usize, wz(i18n::retention_title(lang)).as_ptr());
    if !ms.sources.is_empty() {
        let sources = CreatePopupMenu();
        let full = ms.sources.iter().filter(|(_, checked)| *checked).count() >= 128;
        for (i, (name, checked)) in ms.sources.iter().enumerate() {
            let disabled = if full && !checked { MF_GRAYED } else { 0 };
            AppendMenuW(sources, MF_STRING | chk(*checked) | disabled, CMD_SOURCE + i,
                wz(&name.replace('&', "&&")).as_ptr());
        }
        AppendMenuW(menu, MF_POPUP, sources as usize, wz(i18n::exclusion_title(lang)).as_ptr());
    }
    // Panel hotkey: one click cycles to the next preset (no rebind dialog).
    AppendMenuW(
        menu,
        MF_STRING,
        CMD_HOTKEY,
        wz(&i18n::menu_hotkey(lang, &ms.hotkey_label)).as_ptr(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, null());

    // size submenu
    radio_submenu(
        menu,
        lang,
        &[Msg::SizeSmall, Msg::SizeNormal, Msg::SizeLarge],
        ms.scale_idx,
        CMD_SIZE0,
        Msg::MenuSize,
    );

    AppendMenuW(menu, MF_STRING, CMD_CAT_PICKER,
        wz(i18n::picker(lang, i18n::PickerText::Title)).as_ptr());

    // sound submenu
    radio_submenu(
        menu,
        lang,
        &[Msg::SoundOff, Msg::SoundEvents],
        ms.sound as usize,
        CMD_SOUND0,
        Msg::MenuSound,
    );

    // window stacking submenu (always on top / normal / hide)
    radio_submenu(
        menu,
        lang,
        &[Msg::WinLevelTop, Msg::WinLevelNormal, Msg::WinLevelHide],
        ms.window_level as usize,
        CMD_WINLEVEL0,
        Msg::MenuWindowLevel,
    );

    AppendMenuW(
        menu,
        MF_STRING | chk(ms.locked),
        CMD_LOCK,
        wz(t(lang, Msg::MenuLock)).as_ptr(),
    );

    // language submenu
    let lang_menu = CreatePopupMenu();
    AppendMenuW(
        lang_menu,
        MF_STRING | chk(lang == Lang::En),
        CMD_LANG_EN,
        wz("English").as_ptr(),
    );
    AppendMenuW(
        lang_menu,
        MF_STRING | chk(lang == Lang::Ko),
        CMD_LANG_KO,
        wz("한국어").as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_POPUP,
        lang_menu as usize,
        wz(t(lang, Msg::MenuLanguage)).as_ptr(),
    );

    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    if !cfg!(feature = "store") {
        AppendMenuW(
            menu,
            MF_STRING | chk(ms.autostart),
            CMD_AUTOSTART,
            wz(t(lang, Msg::MenuAutostart)).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING | chk(ms.auto_update),
            CMD_AUTOUPDATE,
            wz(t(lang, Msg::MenuAutoUpdate)).as_ptr(),
        );
    }
    AppendMenuW(
        menu,
        MF_STRING,
        CMD_ABOUT,
        wz(t(lang, Msg::MenuAbout)).as_ptr(),
    );
    AppendMenuW(
        menu,
        MF_STRING,
        CMD_GITHUB,
        wz(t(lang, Msg::MenuGithub)).as_ptr(),
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(
        menu,
        MF_STRING,
        CMD_EXIT,
        wz(t(lang, Msg::MenuExit)).as_ptr(),
    );

    menu
}

unsafe fn show_menu(hwnd: HWND, ms: &MenuSnapshot) -> usize {
    let menu = create_context_menu(ms);
    let pt = cursor_pos();
    SetForegroundWindow(hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
        pt.x,
        pt.y,
        0,
        hwnd,
        null(),
    );
    PostMessageW(hwnd, WM_NULL, 0, 0);
    DestroyMenu(menu);
    cmd as usize
}

fn menu_snapshot() -> Option<MenuSnapshot> {
    with_app(|a| MenuSnapshot {
        sources: a.pet.privacy_sources().into_iter().map(|s| {
            let checked = a.pet.st.excludes(&s);
            (s, checked)
        }).collect(),
        retention: a.pet.st.retention_days,
        locked: a.pet.st.locked,
        scale_idx: a.pet.st.scale_idx,
        sound: a.pet.st.sound_mode,
        window_level: a.pet.window_level(),
        autostart: unsafe { autostart_enabled() },
        lang: a.pet.lang(),
        capture: a.pet.st.clip_capture,
        autoclose: a.pet.st.panel_autoclose,
        paste_on_select: a.pet.paste_on_select(),
        panel_open: a.pet.panel_open(),
        hotkey_label: a.hotkey_label.clone(),
        auto_update: a.pet.st.auto_update,
        update: a.pet.update_available().map(str::to_string),
    })
}

unsafe fn open_menu(hwnd: HWND) {
    if let Some(ms) = menu_snapshot() {
        let target = super::win_focus::PasteTarget::for_menu();
        let cmd = show_menu(hwnd, &ms);
        match cmd {
            id if id >= CMD_SOURCE => {
                if let Some((name, _)) = ms.sources.get(id - CMD_SOURCE) {
                    with_app(|a| a.pet.apply_menu_action(crate::menu::MenuAction::ToggleExcludedSource(name.clone())));
                }
            }
            60..=63 => {
                let days = [0, 1, 7, 30][cmd - CMD_RETAIN];
                with_app(|a| a.pet.apply_menu_action(crate::menu::MenuAction::SetRetention(days)));
            }
            0 => {}
            CMD_EXIT => {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            }
            CMD_ABOUT => {
                let clips = with_app(|a| a.pet.clips.len()).unwrap_or(0);
                let text = i18n::about_text(
                    ms.lang,
                    env!("CARGO_PKG_VERSION"),
                    &ms.hotkey_label,
                    clips,
                );
                MessageBoxW(
                    hwnd,
                    wz(&text).as_ptr(),
                    wz(t(ms.lang, Msg::MenuAbout)).as_ptr(),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
            CMD_GITHUB => crate::update::open_github(),
            CMD_AUTOSTART => {
                if !cfg!(feature = "store") { set_autostart(!ms.autostart); }
            }
            CMD_UPDATE => {
                if cfg!(feature = "store") { return; }
                with_app(|a| {
                    if let Some(v) = a.pet.update_available().map(str::to_string) {
                        update::begin_install(&v);
                        a.pet.notify_update_downloading();
                    }
                });
            }
            CMD_AUTOUPDATE => {
                if cfg!(feature = "store") { return; }
                with_app(|a| {
                    a.pet.st.auto_update = !a.pet.st.auto_update;
                    update::set_enabled(a.pet.st.auto_update);
                    a.pet.dirty = true;
                });
            }

            CMD_APP_MANAGER => {
                with_app(|a| { a.pet.open_app_manager(); a.apply_size(); });
            }
            CMD_PANEL => {
                with_app(|a| {
                    a.paste_target = target;
                    a.pet.show_window();
                    a.pet.toggle_panel();
                    a.apply_window_level();
                });
            }
            CMD_CAPTURE => {
                with_app(|a| {
                    a.pet.apply_menu_action(MenuAction::ToggleCapture);
                });
            }
            CMD_AUTOCLOSE => {
                with_app(|a| a.pet.toggle_panel_autoclose());
            }
            CMD_PASTEONSELECT => {
                with_app(|a| a.pet.toggle_paste_on_select());
            }
            CMD_HOTKEY => {
                with_app(|a| {
                    // core advances + persists the spec; we re-register the OS
                    // hotkey (which may fall back on a clash) and show the label
                    // that actually stuck.
                    let spec = a.pet.cycle_hotkey();
                    let reg = unsafe {
                        UnregisterHotKey(hwnd, HOTKEY_ID);
                        register_panel_hotkey(hwnd, &spec)
                    };
                    let label = reg.label();
                    a.pet.set_panel_hint(label.clone());
                    a.hotkey_label = label;
                    // If this preset is OS-reserved, replace cycle_hotkey's
                    // chord toast with the explicit fallback explanation.
                    if matches!(reg, HotkeyReg::None) { a.pet.notify_hotkey_failed(); }
                    if let HotkeyReg::Fallback { wanted, used } = &reg {
                        a.pet.notify_hotkey_fallback(wanted, used);
                    }
                });
            }
            CMD_LOCK => {
                with_app(|a| {
                    a.pet.st.locked = !a.pet.st.locked;
                    a.pet.dirty = true;
                });
            }
            CMD_LANG_EN => {
                with_app(|a| {
                    a.pet.st.set_lang(Lang::En);
                    a.pet.dirty = true;
                });
            }
            CMD_LANG_KO => {
                with_app(|a| {
                    a.pet.st.set_lang(Lang::Ko);
                    a.pet.dirty = true;
                });
            }
            c if (CMD_SIZE0..CMD_SIZE0 + SCALES.len()).contains(&c) => {
                with_app(|a| {
                    a.pet.set_scale_idx(c - CMD_SIZE0);
                });
            }
            c if (CMD_SOUND0..CMD_SOUND0 + 2).contains(&c) => {
                with_app(|a| {
                    a.pet.st.sound_mode = (c - CMD_SOUND0) as u8;
                    a.pet.dirty = true;
                });
            }
            c if (CMD_WINLEVEL0..CMD_WINLEVEL0 + 3).contains(&c) => {
                with_app(|a| {
                    a.pet.set_window_level((c - CMD_WINLEVEL0) as u8);
                    a.apply_window_level();
                });
            }
            CMD_CAT_PICKER => {
                with_app(|a| { a.pet.show_window(); a.apply_window_level(); a.pet.apply_menu_action(MenuAction::OpenCatPicker); });
            }
            _ => {}
        }
    }
}

// ---- wndproc -------------------------------------------------------------------------

/// Maps a Win32 virtual-key (+ Ctrl state) to a panel [`NavKey`]. Shared by
/// the cat window's WM_KEYDOWN and the flyout window's.
fn map_nav_key(vk: u16, ctrl: bool) -> Option<NavKey> {
    match vk {
        0x26 => Some(NavKey::Up),        // VK_UP
        0x28 => Some(NavKey::Down),      // VK_DOWN
        0x21 => Some(NavKey::PageUp),    // VK_PRIOR
        0x22 => Some(NavKey::PageDown),  // VK_NEXT
        0x24 => Some(NavKey::Home),      // VK_HOME
        0x23 => Some(NavKey::End),       // VK_END
        0x27 => Some(NavKey::Right),     // VK_RIGHT: reveal row actions
        0x25 => Some(NavKey::Left),      // VK_LEFT: collapse row actions
        0x0D if ctrl => Some(NavKey::PasteText), // Ctrl+Enter: paste as plain text
        0x0D => Some(NavKey::Enter),     // VK_RETURN
        0x2E => Some(NavKey::Delete),    // VK_DELETE
        0x08 => Some(NavKey::Backspace), // VK_BACK
        0x1B => Some(NavKey::Esc),       // VK_ESCAPE
        0x09 => Some(NavKey::Tab),       // VK_TAB: source filter
        0x41 if ctrl => Some(NavKey::SelectAll),
        0x54 if ctrl => Some(NavKey::Tags), // Ctrl+T: edit tags
        0x50 if ctrl => Some(NavKey::Pin),  // Ctrl+P: pin clip
        0x5A if ctrl => Some(NavKey::Undo), // Ctrl+Z: undo delete
        // Ctrl+0..9: quick-copy the nth row from the top
        k @ 0x30..=0x39 if ctrl => Some(NavKey::Quick((k - 0x30) as u8)),
        k @ 0x60..=0x69 if ctrl => Some(NavKey::Quick((k - 0x60) as u8)), // numpad
        _ => None,
    }
}

/// Screen-pixel anchor for the flyout: the focused app's text caret (its
/// bottom-left, so the panel drops below the caret like Win+V), or `None`
/// when the foreground app exposes no Win32 caret (Chromium/Electron/UWP) —
/// the caller then falls back to the mouse cursor. Reads caret *geometry*
/// only via `GetGUIThreadInfo`; never any window text or contents (privacy:
/// golden rule #1).
unsafe fn caret_screen_pos() -> Option<(i32, i32)> {
    let fg = GetForegroundWindow();
    if fg.is_null() {
        return None;
    }
    let tid = GetWindowThreadProcessId(fg, null_mut());
    if tid == 0 {
        return None;
    }
    let mut gti: GUITHREADINFO = std::mem::zeroed();
    gti.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
    if GetGUIThreadInfo(tid, &mut gti) == 0 || gti.hwndCaret.is_null() {
        return None;
    }
    let r = gti.rcCaret;
    if r.right <= r.left && r.bottom <= r.top {
        return None; // no real caret rect (e.g. a focused button)
    }
    let mut pt = POINT { x: r.left, y: r.bottom }; // caret bottom-left
    if ClientToScreen(gti.hwndCaret, &mut pt) == 0 {
        return None;
    }
    Some((pt.x, pt.y))
}

/// Paste only into an explicitly active search/tag/workbench editor. Read outside the
/// App borrow: delayed clipboard rendering can dispatch window messages.
unsafe fn paste_workbench_editor(hwnd: HWND, key: WPARAM) -> bool {
    if key as u16 != 0x56 || GetKeyState(0x11) >= 0 {
        return false;
    }
    if !with_app(|a| a.pet.panel_editor_accepts_paste()).unwrap_or(false) {
        return false;
    }
    for attempt in 0..5 {
        if attempt > 0 {
            Sleep(15);
        }
        if OpenClipboard(hwnd) == 0 {
            continue;
        }
        let text = read_unicode_open();
        CloseClipboard();
        if let Some(text) = text {
            with_app(|a| {
                let bridge = if hwnd == a.flyout_hwnd { &mut a.fly_accessibility } else { &mut a.accessibility };
                if let Some(bridge) = bridge.as_mut() {
                    let (handled, command) = bridge.paste(&a.pet, &text);
                    if let Some(command) = command { a.pet.apply_accessibility_command(command); }
                    if handled { return; }
                }
                a.pet.panel_editor_paste(&text);
            });
        }
        break;
    }
    true
}

/// Capture the requested row before entering the modal loop, where clipboard changes
/// can reorder history. The app remains available to dispatch capture and timer events.
unsafe fn open_ocr_preview(owner: HWND) -> bool {
    let mut handled = false;
    let request = with_app(|a| {
        let flyout = owner == a.flyout_hwnd;
        let panel_open = if flyout {
            a.pet.flyout_open()
        } else {
            a.pet.embedded_panel_open()
        };
        if a.ocr_preview_owner.is_some()
            || !panel_open
            || a.pet.workbench.open
            || a.pet.cat_picker.is_some()
            || a.pet.app_manager_open()
            || a.pet.panel.tag_edit.is_some()
        {
            return None;
        }
        let id = a.pet.panel.selected_id(&a.pet.clips)?;
        let clip = a.pet.clips.get(id)?;
        clip.image.as_ref()?;
        handled = true;
        let Some(text) = a.pet.retained_ocr_text(id, clip.image_generation, crate::clipboard::now_ts()).map(str::to_owned) else {
            a.ocr_notice(id, i18n::ImageTextMessage::Missing);
            return None;
        };
        let generation = clip.image_generation;
        let lang = a.pet.lang();
        a.ocr_preview_owner = Some(owner);
        Some((id, generation, flyout, lang, text))
    })
    .flatten();
    if let Some((id, generation, flyout, lang, text)) = request {
        let shown = super::win_ocr_preview::show(owner, lang, &text, (id, generation),
            |(id, gen)| with_app(|a| a.pet.retained_ocr_text(id, gen, crate::clipboard::now_ts()).is_some()).unwrap_or(false),
            |(id, gen), selection| {
                with_app(|a| {
                    let write = super::win_privacy::write_text_when(a.hwnd, &selection, None, ||
                        a.pet.retained_ocr_text(id, gen, crate::clipboard::now_ts()).is_some());
                    if let Some(write) = write { write.acknowledge(&mut a.suppress_clip, false); }
                });
            });
        with_app(|a| {
            a.ocr_preview_owner = None;
            if a.pet.restore_image_preview(id, generation, flyout) {
                if GetForegroundWindow() == owner {
                    SetFocus(owner);
                }
                if !shown {
                    a.ocr_notice(id, i18n::ImageTextMessage::Failed);
                }
            }
        });
    }
    handled
}

/// Messages for the flyout window are routed here (it shares the class +
/// wndproc with the cat window). Only the panel-relevant messages are
/// handled; everything else defers to `DefWindowProcW`.
unsafe fn flyout_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Queued input/focus events from a retired surface cannot touch its successor.
    if !with_app(|a| a.reconcile_flyout()).unwrap_or(false) {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            with_app(|a| a.flyout_lbutton_down(lp));
            0
        }
        WM_MOUSEMOVE => {
            with_app(|a| a.flyout_mouse_move(lp));
            0
        }
        WM_LBUTTONUP => {
            with_app(|a| a.flyout_lbutton_up());
            0
        }
        WM_MOUSEWHEEL => {
            with_app(|a| {
                let delta = App::wheel_delta(wp);
                if delta != 0 {
                    a.pet.panel_wheel(if delta > 0 { -1 } else { 1 });
                }
            });
            0
        }
        WM_CHAR => {
            with_app(|a| a.panel_char_utf16(wp as u16));
            0
        }
        WM_SYSKEYDOWN if wp == 0x79 && GetKeyState(0x12) >= 0 && with_app(|a| a.pet.panel_open() && a.ocr_key(wp as u16)).unwrap_or(false) => 0,
        WM_KEYDOWN if wp == 0x78 && open_ocr_preview(hwnd) => 0,
        WM_KEYDOWN => {
            if wp == 0x0d && lp as usize & (1 << 30) != 0
                && with_app(|a| a.pet.app_manager_open()).unwrap_or(false) { return 0; }
            if with_app(|a| a.accessibility_key(hwnd, wp as u16, lp as usize & (1 << 30) != 0)).unwrap_or(false) { return 0; }
            if with_app(|a| a.ocr_key(wp as u16)).unwrap_or(false) { return 0; }
            if paste_workbench_editor(hwnd, wp) {
                return 0;
            }
            let ctrl = GetKeyState(0x11) < 0; // VK_CONTROL
            if let Some(key) = map_nav_key(wp as u16, ctrl) {
                with_app(|a| a.flyout_nav(key));
                0
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_KILLFOCUS => {
            // clicked away: dismiss the flyout (the borrow guard makes the
            // hide-triggered re-entrant WM_KILLFOCUS a no-op)
            with_app(|a| { if a.ocr_preview_owner != Some(hwnd) { a.hide_flyout(); } });
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// WM_CLIPBOARDUPDATE has no payload. Resolve the owner and generation under
/// the read lock, and retry on a tick if a competing process still holds it.
unsafe fn capture_notification(hwnd: HWND, seq: u32, epoch: u64) {
    use super::{win_capture::Request, win_privacy::ClipboardIdentity};
    let allowed = |a: &App| !a.close_requested && a.pet.st.clip_capture
        && a.pet.capture_epoch.load(std::sync::atomic::Ordering::Acquire) == epoch
        && a.pet.capture_boundary.generation(epoch) != Some(seq as isize);
    if GetClipboardSequenceNumber() != seq || !with_app(|a| allowed(a)).unwrap_or(false) { return; }
    if !with_app(|a| a.capture_worker.has_room()).unwrap_or(false) {
        with_app(|a| a.retry_capture = Some((seq, epoch)));
        return;
    }
    let mut origin = None;
    let mut identity = None;
    let mut permit = None;
    let skip_open = || with_app(|a| {
        if !allowed(a) { return true; }
        let current = ClipboardIdentity::current_open();
        if a.observed_clip == Some(current) || a.suppress_clip == Some(current) {
            return ClipboardIdentity::skip_notification(&mut a.observed_clip, &mut a.suppress_clip);
        }
        let path = super::win_privacy::owner_path();
        let source = path.as_deref().and_then(super::win_privacy::app_name);
        if source.as_deref().is_some_and(|s| a.pet.st.excludes(s)) { return true; }
        origin = Some((source, path));
        false
    }).unwrap_or(true);
    let (retry, content) = poll_capture_lock((seq, epoch), || OpenClipboard(hwnd) != 0,
        || {
            let (observed, snapshot) = read_open_clipboard_snapshot(Some(seq), skip_open, |bytes| {
                permit = with_app(|a| a.capture_worker.reserve(bytes)).flatten();
                permit.is_some()
            });
            identity = observed;
            snapshot
        });
    with_app(|a| {
        if !allowed(a) { return; }
        a.retry_capture = retry;
        if identity.is_none() {
            a.retry_capture = Some((GetClipboardSequenceNumber(), epoch));
            return;
        }
        if let (Some((source, path)), Some(snapshot), Some(permit)) = (origin, content, permit) {
            let request = Request { epoch, observed_at: crate::clipboard::now_ts(), source, path, snapshot };
            if a.capture_worker.submit_reserved(request, permit).is_err() {
                // Ordinary identity publication is transactional: a rejected
                // enqueue must remain eligible for the next bounded UI tick.
                a.retry_capture = Some((GetClipboardSequenceNumber(), epoch));
                return;
            }
        }
        if identity.is_some() {
            a.observed_clip = identity;
            if a.suppress_clip != identity { a.suppress_clip = None; }
        }
    });
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_KEYDOWN && wp == 0x75 && GetKeyState(0x11) < 0 && lp as usize & (1 << 30) == 0
        && with_app(|a| a.accessibility_key(hwnd, wp as u16, false)).unwrap_or(false) { return 0; }
    if msg == super::win_accessibility::WM_ACCESSIBILITY {
        with_app(|a| a.accessibility_actions(hwnd));
        return 0;
    }
    // OCR F-keys are literal single-press commands, not Ctrl+F4,
    // Shift+F10 or autorepeat. Modified keys retain ordinary Windows handling.
    if matches!(msg, WM_KEYDOWN | WM_SYSKEYDOWN) && (0x77..=0x79).contains(&wp) {
        let ctrl = GetKeyState(0x11) < 0 || GetKeyState(0x5B) < 0 || GetKeyState(0x5C) < 0;
        let shift = GetKeyState(0x10) < 0;
        let alt = GetKeyState(0x12) < 0;
        let repeat = lp as usize & (1 << 30) != 0;
        if !hotkey::accept_function_command(ctrl, shift, alt, repeat) {
            return if ctrl || shift || alt { DefWindowProcW(hwnd, msg, wp, lp) } else { 0 };
        }
    }
    // The flyout window shares this wndproc; route its messages separately.
    if with_app(|a| !a.flyout_hwnd.is_null() && a.flyout_hwnd == hwnd).unwrap_or(false) {
        return flyout_proc(hwnd, msg, wp, lp);
    }
    match msg {
        WM_TIMER => {
            if wp == TIMER_ID {
                if let Some((seq, epoch)) = with_app(|a| a.retry_capture.take()).flatten() {
                    capture_notification(hwnd, seq, epoch);
                }
                // restart request must run outside the APP borrow: DestroyWindow
                // re-enters the wndproc and WM_DESTROY needs `with_app`
                if with_app(|a| a.tick()).unwrap_or(false) {
                    update::restart();
                    DestroyWindow(hwnd);
                }
                if with_app(|a| a.close_requested && a.capture_worker.is_idle()).unwrap_or(false) {
                    DestroyWindow(hwnd);
                }
            }
            0
        }
        WM_CLIPBOARDUPDATE => {
            let epoch = with_app(|a| a.pet.capture_epoch.load(std::sync::atomic::Ordering::Acquire));
            if let Some(epoch) = epoch { capture_notification(hwnd, GetClipboardSequenceNumber(), epoch); }
            0
        }
        WM_HOTKEY => {

            if wp as i32 == HOTKEY_ID {
                with_app(|a| {
                    // The hotkey opens the panel as a caret-anchored flyout in
                    // its own window (Win+V parity); the cat never moves. Grab
                    // the paste target and the caret position *before* the
                    // flyout steals focus — otherwise the foreground would only
                    // ever read as ourselves. Only on a fresh open; a re-press
                    // while it's up keeps the original target + anchor.
                    if !a.pet.flyout_open() {
                        a.capture_paste_target();
                        a.flyout_anchor = caret_screen_pos();
                    }
                    a.pet.open_flyout();
                    a.show_flyout();
                });
            }
            0
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
            with_app(|a| {
                let (cx, cy) = a.client_xy(lp);
                if let Some(bridge) = a.accessibility.as_mut() { bridge.pointer(&a.pet, cx, cy); }
                if let Some(action) = a.pet.companion_action_at(cx, cy) {
                    a.capture_paste_target();
                    a.pet.cancel_cat_press();
                    a.pet.apply_menu_action(action);
                    return;
                }
                // header strip / resize grip start a card drag (the grip
                // pokes slightly past the card edge, hence the extra check)
                if a.pet.embedded_panel_open() && a.pet.panel_drag_start(cx, cy) {
                    a.begin_panel_drag(hwnd);
                    return;
                }
                if a.pet.embedded_panel_open() && a.pet.panel_hit(cx, cy) {
                    // panel interactions act on press; no dragging from there
                    if let Some(pick) = a.pet.panel_click(cx, cy) {
                        a.copy_back(pick);
                    }
                    return;
                }
                if !a.pet.cat_press(cx, cy) { return; }
                a.mouse_down = true;
                a.drag_moved = false;
                a.drag_cursor = cursor_pos();
                a.drag_win = a.window_pos();
                SetCapture(hwnd);
            });
            0
        }
        WM_MOUSEMOVE => {
            with_app(|a| {
                let (cx, cy) = a.client_xy(lp);
                a.pet.set_cursor(cx, cy);
                a.pet.cat_motion(cx, cy);
                a.hover_bridge = false;
                if !a.hover_tracking {
                    a.hover_tracking = true;
                    a.pet.set_hover(true);
                    let mut tme = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    TrackMouseEvent(&mut tme);
                }
                if a.pet.embedded_panel_open() && a.panel_drag {
                    // card drag: feed screen-pixel deltas as panel units (1.0);
                    // the tick applies the new layout (resize + shift)
                    a.panel_drag_step();
                } else if a.mouse_down && !a.pet.st.locked {
                    let pt = cursor_pos();
                    let dx = pt.x - a.drag_cursor.x;
                    let dy = pt.y - a.drag_cursor.y;
                    if a.drag_moved || dx.abs() > 3 || dy.abs() > 3 {
                        a.pet.cancel_cat_press();
                        a.drag_moved = true;
                        if a.pet.embedded_panel_open() {
                            // cat-body drag with the panel open: slide the cat,
                            // keep the card fixed (incremental, re-base each step;
                            // the tick applies the window shift). Don't move the
                            // whole window — that would drag the card along.
                            a.pet.drag_pet(dx as f32, dy as f32);
                            a.drag_cursor = pt;
                        } else {
                            SetWindowPos(
                                hwnd,
                                null_mut(),
                                a.drag_win.0 + dx,
                                a.drag_win.1 + dy,
                                0,
                                0,
                                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                            );
                        }
                    }
                }
            });
            0
        }
        WM_MOUSELEAVE => {
            with_app(|a| {
                // Alpha gaps send WM_MOUSELEAVE even while the pointer stays
                // inside our client. Preserve an existing real hover across
                // that gap; the next bounded tick clears it on rectangle exit.
                a.hover_bridge = a.hover_tracking && !a.pet.panel_open()
                    && IsWindowVisible(hwnd) != 0 && a.cursor_in_client();
                if !a.hover_bridge {
                    a.pet.set_hover(false);
                    a.pet.clear_cursor();
                }
                a.hover_tracking = false;
            });
            0
        }
        WM_LBUTTONUP => {
            with_app(|a| {
                if a.pet.embedded_panel_open() && a.panel_drag {
                    a.panel_drag = false;
                    a.pet.panel_drag_end();
                    ReleaseCapture();
                    return;
                }
                if a.mouse_down {
                    a.mouse_down = false;
                    if a.drag_moved {
                        // a panel-open cat drag lives in the card offset (already
                        // persisted by drag_pet); only a plain window move needs
                        // its new screen position saved
                        if !a.pet.embedded_panel_open() {
                            let (x, y) = a.window_pos();
                            a.pet.save_pos(x, y);
                        }
                    } else {
                        let (cx, cy) = a.client_xy(lp);
                        a.pet.cat_release(cx, cy);
                    }
                    ReleaseCapture();
                }
            });
            0
        }
        WM_CAPTURECHANGED => {
            with_app(|a| {
                a.pet.cancel_cat_press();
                a.mouse_down = false;
                if a.pet.embedded_panel_open() && a.panel_drag { a.panel_drag = false; a.pet.panel_drag_end(); }
            });
            0
        }
        WM_MBUTTONUP => {
            with_app(|a| {
                if !a.pet.embedded_panel_open() { a.capture_paste_target(); }
                a.pet.toggle_panel();
                a.reconcile_flyout();
            });
            0
        }
        WM_MOUSEWHEEL => {
            with_app(|a| {
                if a.pet.embedded_panel_open() {
                    let delta = App::wheel_delta(wp);
                    if delta != 0 {
                        a.pet.panel_wheel(if delta > 0 { -1 } else { 1 });
                    }
                }
            });
            0
        }
        WM_CHAR => {
            with_app(|a| {
                if a.pet.embedded_panel_open() {
                    a.panel_char_utf16(wp as u16);
                }
            });
            0
        }
        WM_SYSKEYDOWN if wp == 0x79 && GetKeyState(0x12) >= 0 && with_app(|a| a.pet.panel_open() && a.ocr_key(wp as u16)).unwrap_or(false) => 0,
        WM_KEYDOWN if wp == 0x78 && open_ocr_preview(hwnd) => 0,
        WM_KEYDOWN => {
            if wp == 0x0d && lp as usize & (1 << 30) != 0
                && with_app(|a| a.pet.app_manager_open()).unwrap_or(false) { return 0; }
            if with_app(|a| a.accessibility_key(hwnd, wp as u16, lp as usize & (1 << 30) != 0)).unwrap_or(false) { return 0; }
            if with_app(|a| a.pet.embedded_panel_open()).unwrap_or(false)
                && paste_workbench_editor(hwnd, wp) {
                return 0;
            }
            let handled = with_app(|a| {
                if !a.pet.embedded_panel_open() {
                    return false;
                }
                let ctrl = GetKeyState(0x11) < 0; // VK_CONTROL
                if a.ocr_key(wp as u16) { return true; }
                let key = map_nav_key(wp as u16, ctrl);
                if let Some(key) = key {
                    if let Some(pick) = a.pet.panel_nav(key) {
                        a.copy_back(pick);
                    }
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if handled {
                0
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
        WM_KILLFOCUS => {
            with_app(|a| { a.pet.set_companion_keyboard_controls(false); a.clear_hover_bridge(); });
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        WM_RBUTTONUP => {
            open_menu(hwnd);
            0
        }
        WM_TRAY => {
            let ev = (lp & 0xFFFF) as u32;
            match ev {
                WM_LBUTTONUP => {
                    // toggle hide/show through the window level so the tray and
                    // the menu's "Hide" agree; un-hide restores the prior level
                    with_app(|a| {
                        if !a.pet.show_window() {
                            a.pet.set_window_level(2);
                        }
                        a.apply_window_level();
                    });
                }
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    open_menu(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_DISPLAYCHANGE => {
            with_app(|a| {
                let (px, py) = a.window_pos();
                let (x, y) = clamp_to_screen(px, py, a.w, a.h);
                if x != px || y != py {
                    SetWindowPos(
                        hwnd,
                        null_mut(),
                        x,
                        y,
                        0,
                        0,
                        SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
            });
            0
        }
        WM_QUERYENDSESSION => {
            with_app(|a| {
                let (x, y) = a.window_pos();
                a.pet.save_pos(x, y);
            });
            1
        }
        WM_CLOSE => {
            // Stop accepting new copies, but keep pumping while already
            // accepted snapshots complete. Never join a converter on the UI
            // thread or lose the last copied image on an ordinary Quit.
            RemoveClipboardFormatListener(hwnd);
            let ready = with_app(|a| {
                a.close_requested = true;
                a.clear_hover_bridge();
                a.cancel_output(false);
                a.retry_capture = None;
                a.poll_captures();
                a.capture_worker.is_idle()
            }).unwrap_or(true);
            if ready { DestroyWindow(hwnd); }
            0
        }
        WM_DESTROY => {
            with_app(|a| {
                let (x, y) = a.window_pos();
                a.pet.save_pos(x, y);
                a.ocr.take();
                KillTimer(hwnd, TIMER_ID);
                UnregisterHotKey(hwnd, HOTKEY_ID);

                RemoveClipboardFormatListener(hwnd);
                tray_remove(hwnd);
            });
            PostQuitMessage(0);
            0
        }
        _ => {
            // explorer restarted: re-add tray icon
            let restored = with_app(|a| {
                if msg == a.taskbar_created && msg != 0 {
                    tray_add(hwnd, a.icon);
                    a.update_tray_tip();
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if restored {
                0
            } else {
                DefWindowProcW(hwnd, msg, wp, lp)
            }
        }
    }
}

fn clamp_to_screen(x: i32, y: i32, w: i32, h: i32) -> (i32, i32) {
    unsafe {
        let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        let nx = x.clamp(vx - w + 60, vx + vw - 60);
        let ny = y.clamp(vy - h + 60, vy + vh - 60);
        (nx, ny)
    }
}

/// The work area (screen pixels, taskbar excluded) of the monitor nearest
/// `hwnd`. Used to keep a freshly opened panel on the same monitor as the pet.
fn monitor_work_rect(hwnd: HWND) -> Option<Rect> {
    unsafe {
        let mon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if mon.is_null() {
            return None;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(mon, &mut mi) == 0 {
            return None;
        }
        let r = mi.rcWork;
        Some(Rect {
            x: r.left as f32,
            y: r.top as f32,
            w: (r.right - r.left) as f32,
            h: (r.bottom - r.top) as f32,
        })
    }
}

// ---- entry ------------------------------------------------------------------------------

pub fn run() {
    unsafe {
        // single instance
        CreateMutexW(null(), 0, wz("Local\\ClipCat-Singleton").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }

        SetProcessDpiAwarenessContext(-4 as _); // PER_MONITOR_AWARE_V2
        // Computer Use enumerates ordinary app windows, excluding tool windows.
        // Manual desktop tests use an isolated profile and opt into taskbar
        // visibility; activation and clipboard paths remain the production ones.
        let discoverable = std::env::var("CLIPCAT_TEST_WINDOW_DISCOVERY").as_deref() == Ok("1")
            && std::env::var_os("CLIPCAT_CONFIG_DIR").is_some_and(|p| !p.is_empty());
        let window_kind = if discoverable { WS_EX_APPWINDOW } else { WS_EX_TOOLWINDOW };
        crate::sound::set_player(super::windows_sound::play);
        crate::sound::init();
        if !cfg!(feature = "store") { migrate_autostart(); }

        let hinst = GetModuleHandleW(null());
        let icon = make_icon();
        let class_name = wz("ClipCatWindow");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: icon,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: icon,
        };
        RegisterClassExW(&wc);

        let st = Persist::load();

        // self-update plumbing: drop the `.old` exe a previous update left
        // behind, then start the daily release check (ADR-0009)
        update::cleanup_old_exe();
        update::set_enabled(st.auto_update);
        update::spawn_checker();

        let scale = SCALES[st.scale_idx.min(2)];
        let (w, h) = window_size(scale);

        // default: bottom-right of the primary work area, desk on the taskbar
        let (mut x, mut y) = if st.has_pos {
            (st.pos_x, st.pos_y)
        } else {
            let mut wa = RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1040,
            };
            SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut wa as *mut _ as *mut c_void, 0);
            (wa.right - w - 28, wa.bottom - h + (h as f32 * 0.05) as i32)
        };
        let (cx, cy) = clamp_to_screen(x, y, w, h);
        x = cx;
        y = cy;

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | window_kind | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            wz("ClipCat").as_ptr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return;
        }

        let (mem_dc, dib, bits) = create_surface(w, h);

        // global panel hotkey (best-effort: a clash with another app falls
        // back to Ctrl+Shift+V; failing that, tray/middle-click still work)
        let reg = register_panel_hotkey(hwnd, &st.hotkey);
        let hotkey_label = reg.label();

        let mut pet = Pet::new(st);
        pet.capture_boundary.install(&pet.capture_epoch, || GetClipboardSequenceNumber() as isize);
        pet.set_panel_hint(hotkey_label.clone());
        if matches!(reg, HotkeyReg::None) { pet.notify_hotkey_failed(); }
        // Tell the user when the configured chord was unavailable, so the
        // displayed fallback label is not a silent mismatch with state.json.
        if let HotkeyReg::Fallback { wanted, used } = &reg {
            pet.notify_hotkey_fallback(wanted, used);
        }

        // The caret-anchored flyout panel (hotkey path) lives in its own
        // layered window, created hidden and shown at the caret on the hotkey.
        // It shares the class + wndproc with the cat window (routed by hwnd)
        // but is *focusable* (no WS_EX_NOACTIVATE) so the search box can take
        // keyboard input. Positioned on the hotkey.
        let (fw, fh) = pet.flyout_size();
        let flyout_hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | window_kind,
            class_name.as_ptr(),
            wz("ClipCat Clipboard").as_ptr(),
            WS_POPUP,
            0,
            0,
            fw,
            fh,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if flyout_hwnd.is_null() {
            return;
        }
        let (fly_mem_dc, fly_dib, fly_bits) = create_surface(fw, fh);

        let capture_worker = super::win_capture::Worker::new(pet.capture_epoch.clone());
        let app = App {
            hwnd,
            accessibility: Some(super::win_accessibility::Bridge::new(hwnd, &pet, crate::accessibility::Surface::Companion)),
            fly_accessibility: Some(super::win_accessibility::Bridge::new(flyout_hwnd, &pet, crate::accessibility::Surface::Flyout)),
            mem_dc,
            dib,
            bits,
            w,
            h,
            pm: tiny_skia::Pixmap::new(w as u32, h as u32).unwrap(),
            pet,
            ocr: None,
            ocr_preview_owner: None,
            suppress_clip: None,
            observed_clip: None,
            retry_capture: None,
            capture_worker,
            output_worker: super::win_output::Worker::default(),
            app_catalog: super::app_catalog::AppCatalogWorker::new(),
            manager_active: false,
            pending_output: None,
            output_serial: 0,
            close_requested: false,
            mouse_down: false,
            drag_moved: false,
            panel_drag: false,
            drag_cursor: POINT { x: 0, y: 0 },
            drag_win: (0, 0),
            hover_tracking: false,
            hover_bridge: false,
            pending_surrogate: None,
            icon,
            taskbar_created: RegisterWindowMessageW(wz("TaskbarCreated").as_ptr()),
            hotkey_label,
            paste_target: None,
            flyout_hwnd,
            fly_mem_dc,
            fly_dib,
            fly_bits,
            fly_w: fw,
            fly_h: fh,
            fly_pm: tiny_skia::Pixmap::new(fw as u32, fh as u32).unwrap(),
            flyout_anchor: None,
            fly_move: false,
        };

        APP.with(|cell| *cell.borrow_mut() = Some(app));

        AddClipboardFormatListener(hwnd);

        tray_add(hwnd, icon);
        with_app(|a| a.update_tray_tip());
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        with_app(|a| {
            a.pet.render(&mut a.pm);
            a.blit();
        }); // first paint
        with_app(|a| a.apply_window_level()); // enforce a persisted level/hide
        SetTimer(hwnd, TIMER_ID, TICK_MS, None);

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod clipboard_tests {
    use super::*;

    #[test]
    fn image_output_history_origin_is_exact_and_preexisting_exclusions_still_allow_selection() {
        let mut pet = Pet::new(Persist::default());
        pet.clips = crate::clipboard::ClipStore::default();
        let image = ClipImage::from_pixmap(&tiny_skia::Pixmap::new(2, 2).unwrap()).unwrap();
        pet.clips.add_image(image.clone(), Some("Synthetic".into()));
        let original = pet.clips.by_index(0).unwrap().clone();
        pet.clips.delete(original.id);
        pet.clips.add_image(image, Some("Synthetic".into()));
        let chosen = pet.clips.by_index(0).unwrap().clone();
        pet.clips.undo_delete();
        let origin = (chosen.id, chosen.image_generation);
        assert!(output_clip_current(&mut pet, origin));
        pet.st.excluded_sources.push("Synthetic".into());
        assert!(output_clip_current(&mut pet, origin), "preexisting exclusions control capture, not explicit access to saved history");
        pet.clips.delete(chosen.id);
        assert!(pet.clips.get(original.id).is_some());
        assert!(!output_clip_current(&mut pet, origin), "identical image bytes in another row cannot authorize a stale selection");
    }

    #[test]
    fn real_hotkey_holder_refuses_competing_registration_then_releases_it() {
        let (ready, chosen) = std::sync::mpsc::sync_channel(1);
        let (release, held) = std::sync::mpsc::channel::<()>();
        let holder = std::thread::spawn(move || unsafe {
            let owner = CreateWindowExW(0, wz("STATIC").as_ptr(), null(), 0,
                0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
            assert!(!owner.is_null());
            // Reserve only a free synthetic chord; never unregister another app.
            let chord = (0..10).find_map(|digit| {
                let key = Hotkey::from_spec(&format!("ctrl+alt+{digit}"));
                register_hotkey(owner, &key).then_some(key)
            }).expect("no free synthetic test hotkey");
            ready.send(chord).unwrap();
            let _ = held.recv(); // Sender drop also releases on test failure.
            UnregisterHotKey(owner, HOTKEY_ID);
            DestroyWindow(owner);
        });
        let key = chosen.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        unsafe {
            let contender = CreateWindowExW(0, wz("STATIC").as_ptr(), null(), 0,
                0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
            assert!(!contender.is_null());
            let refused = !register_hotkey(contender, &key);
            drop(release);
            holder.join().unwrap();
            let recovered = register_hotkey(contender, &key);
            UnregisterHotKey(contender, HOTKEY_ID);
            DestroyWindow(contender);
            assert!(refused, "must not steal another thread's registered shortcut");
            assert!(recovered, "the same chord must become available after release");
        }
    }

    static TEST_CLIPBOARD: std::sync::Mutex<()> = std::sync::Mutex::new(());

    unsafe fn open_fixture_clipboard(hwnd: HWND) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        loop {
            if OpenClipboard(hwnd) != 0 { return true; }
            if std::time::Instant::now() >= deadline {
                eprintln!("fixture clipboard acquisition timed out; holder={:?}",
                    windows_sys::Win32::System::DataExchange::GetOpenClipboardWindow());
                return false;
            }
            Sleep(10);
        }
    }

    #[test]
    fn stale_or_unreserved_snapshot_does_not_acknowledge_new_clipboard_content() {
        let _serial = TEST_CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let owner = CreateWindowExW(0, wz("STATIC").as_ptr(), null(), 0,
                0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
            assert!(!owner.is_null());
            let _receipt = set_clipboard_rich(owner, "newer synthetic copy", None, false).unwrap();
            assert!(open_fixture_clipboard(owner));
            let sequence = GetClipboardSequenceNumber();
            let (identity, content) = read_open_clipboard_snapshot(Some(sequence.wrapping_sub(1)),
                || panic!("stale generation must not consume suppression or source"),
                |_| panic!("stale generation must not allocate"));
            assert!(identity.is_none() && content.is_none());
            assert!(open_fixture_clipboard(owner));
            let (identity, content) = read_open_clipboard_snapshot(Some(sequence), || false, |_| false);
            assert!(identity.is_none() && content.is_none(), "capacity rejection must remain eligible for retry");
            assert!(matches!(read_clipboard_content(owner, || false),
                Some(CapturedClip::Text(text, _)) if text == "newer synthetic copy"));
            DestroyWindow(owner);
        }
    }

    #[test]
    fn fixture_write_waits_for_a_competing_reader_without_skipping_the_write() {
        let _serial = TEST_CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let owner = CreateWindowExW(0, wz("STATIC").as_ptr(), null(), 0,
                0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
            assert!(!owner.is_null());
            let acquired = std::thread::scope(|scope| {
                let (ready, started) = std::sync::mpsc::sync_channel(0);
                scope.spawn(move || {
                    let reader = CreateWindowExW(0, wz("STATIC").as_ptr(), null(), 0,
                        0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
                    assert!(!reader.is_null());
                    let locked = (0..100).any(|_| {
                        if OpenClipboard(reader) != 0 { return true; }
                        Sleep(10);
                        false
                    });
                    assert!(locked, "could not arrange competing clipboard reader");
                    ready.send(()).unwrap();
                    Sleep(80);
                    assert_ne!(CloseClipboard(), 0);
                    DestroyWindow(reader);
                });
                started.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
                let acquired = open_fixture_clipboard(owner);
                if acquired {
                    // Preserve the real operation after acquisition, rather than
                    // treating contention as permission to skip the assertion.
                    assert_ne!(EmptyClipboard(), 0);
                    assert!(write_format(CF_UNICODETEXT, &[b'x', 0, 0, 0]));
                    assert_ne!(CloseClipboard(), 0);
                }
                acquired
            });
            let text_matches = acquired && matches!(read_clipboard_content(owner, || false),
                Some(CapturedClip::Text(text, _)) if text == "x");
            DestroyWindow(owner);
            assert!(acquired, "fixture failed to acquire clipboard after reader released it");
            assert!(text_matches, "the acquired fixture must perform the actual write");
        }
    }

    #[test]
    fn native_context_menu_exposes_localized_paste_on_select_setting() {
        for (lang, paste_on_select) in [(Lang::En, false), (Lang::En, true), (Lang::Ko, false), (Lang::Ko, true)] {
            let snapshot = MenuSnapshot {
                sources: Vec::new(), retention: 0, locked: false, scale_idx: 1,
                sound: 0, window_level: 0, autostart: false, lang, capture: true,
                autoclose: true, paste_on_select, panel_open: false, hotkey_label: "CTRL+SHIFT+V".into(),
                auto_update: false, update: None,
            };
            unsafe {
                let menu = create_context_menu(&snapshot);
                assert!(!menu.is_null());
                assert_ne!(GetMenuState(menu, CMD_APP_MANAGER as u32, MF_BYCOMMAND), u32::MAX,
                    "app capture manager remains available with empty history in {lang:?}");
                let mut manager_label = [0u16; 128];
                let size = GetMenuStringW(menu, CMD_APP_MANAGER as u32, manager_label.as_mut_ptr(), manager_label.len() as i32, MF_BYCOMMAND);
                assert_eq!(String::from_utf16_lossy(&manager_label[..size as usize]), t(lang, Msg::MenuAppCapture));
                assert_eq!(GetMenuState(menu, 56, MF_BYCOMMAND), u32::MAX,
                    "removed paste queue command must be absent in {lang:?}");
                let found = (0..GetMenuItemCount(menu)).find(|&index| {
                    let mut text = [0u16; 256];
                    let size = GetMenuStringW(menu, index as u32, text.as_mut_ptr(), text.len() as i32, MF_BYPOSITION);
                    String::from_utf16_lossy(&text[..size as usize]) == t(lang, Msg::MenuPasteOnSelect)
                });
                let state = found.map(|index| {
                    assert_eq!(GetMenuItemID(menu, index), CMD_PASTEONSELECT as u32);
                    GetMenuState(menu, index as u32, MF_BYPOSITION)
                });
                DestroyMenu(menu);
                assert!(found.is_some(), "native menu must expose {}", t(lang, Msg::MenuPasteOnSelect));
                assert_eq!(state.unwrap() & MF_CHECKED != 0, paste_on_select);
            }
        }
    }

    // Ordinary round-trip checks tolerate competing OS clipboard consumers.
    // Product notifications use the UI timer for rescheduling.
    unsafe fn read_clipboard_content(hwnd: HWND, skip_open: impl FnOnce() -> bool) -> Option<CapturedClip> {
        for attempt in 0..5 {
            if attempt > 0 { Sleep(15); }
            if OpenClipboard(hwnd) != 0 { return read_open_clipboard_content(skip_open); }
        }
        None
    }

    #[test]
    fn timer_retries_busy_clipboard_once_per_tick() {
        let request = (23, 8);
        let mut opens = 0;
        let (retry, value) = poll_capture_lock::<()>(request, || { opens += 1; false }, || panic!("clipboard still locked"));
        assert_eq!(opens, 1, "one lock attempt per UI tick");
        assert_eq!((retry, value), (Some(request), None));
        let (retry, value) = poll_capture_lock(retry.unwrap(), || { opens += 1; true }, || Some("released"));
        assert_eq!(opens, 2);
        assert_eq!((retry, value), (None, Some("released")));
    }

    const TARGET_ENV: &str = "CLIPCAT_SYNTHETIC_EDIT_DIR";
    const FIRST: &str = "history-direct";
    const SECOND: &str = "history-restored";

    unsafe fn pump_messages(mut observe: impl FnMut(&MSG)) {
        let mut msg: MSG = std::mem::zeroed();
        while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            observe(&msg);
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    thread_local! {
        static EDITOR_EVENTS: RefCell<std::collections::VecDeque<String>> = const { RefCell::new(std::collections::VecDeque::new()) };
        static FRAME_ACTIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    fn note_editor_event(message: String) {
        EDITOR_EVENTS.with(|events| {
            let mut events = events.borrow_mut();
            if events.len() == 40 { events.pop_front(); }
            events.push_back(message);
        });
    }

    // A normal single-document editor forwards activation focus to its view.
    // A stock STATIC top-level keeps focus on itself after asynchronous activation.
    unsafe extern "system" fn editor_frame(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        if msg == WM_ACTIVATE { FRAME_ACTIVE.with(|active| active.set(wp as u16 != WA_INACTIVE as u16)); }
        if matches!(msg, WM_ACTIVATE | WM_ACTIVATEAPP | WM_SETFOCUS | WM_KILLFOCUS | WM_ENTERMENULOOP | WM_EXITMENULOOP | WM_SYSCOMMAND) {
            note_editor_event(format!("frame({msg:#x},{wp:#x})"));
        }
        if msg == WM_SETFOCUS {
            let edit = GetDlgItem(hwnd, 1);
            if !edit.is_null() { SetFocus(edit); return 0; }
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }

    #[test]
    fn synthetic_external_edit_fixture() {
        let Some(path) = std::env::var_os(TARGET_ENV) else {
            return;
        };
        let dir = std::path::PathBuf::from(path);
        unsafe {
            let module = GetModuleHandleW(null());
            let class = wz("ClipCatSyntheticEditor");
            let mut wc: WNDCLASSEXW = std::mem::zeroed();
            wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
            wc.lpfnWndProc = Some(editor_frame);
            wc.hInstance = module;
            wc.lpszClassName = class.as_ptr();
            assert_ne!(RegisterClassExW(&wc), 0);
            let top = CreateWindowExW(
                WS_EX_TOPMOST,
                class.as_ptr(),
                wz("ClipCat test target").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                10,
                10,
                320,
                150,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            let edit = CreateWindowExW(
                0,
                wz("EDIT").as_ptr(),
                null(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                5,
                5,
                280,
                40,
                top,
                1usize as HMENU,
                module,
                null(),
            );
            assert!(!top.is_null() && !edit.is_null());
            ShowWindow(top, SW_SHOWNOACTIVATE);
            pump_messages(|_| {});
            // A background test runner does not necessarily have foreground
            // rights. Activate only this visible synthetic EDIT with real input
            // instead of assuming SetForegroundWindow conferred those rights.
            let mut point = POINT { x: 20, y: 15 };
            assert_ne!(ClientToScreen(edit, &mut point), 0);
            assert_eq!(WindowFromPoint(point), edit, "synthetic EDIT must be unobscured before click");
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{INPUT_MOUSE, MOUSEINPUT,
                MOUSEEVENTF_MOVE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_VIRTUALDESK,
                MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP};
            let x = ((i64::from(point.x - GetSystemMetrics(SM_XVIRTUALSCREEN)) * 65535)
                / i64::from(GetSystemMetrics(SM_CXVIRTUALSCREEN) - 1)) as i32;
            let y = ((i64::from(point.y - GetSystemMetrics(SM_YVIRTUALSCREEN)) * 65535)
                / i64::from(GetSystemMetrics(SM_CYVIRTUALSCREEN) - 1)) as i32;
            let inputs = [MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP].map(|flags| INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: windows_sys::Win32::UI::Input::KeyboardAndMouse::INPUT_0 {
                    mi: MOUSEINPUT { dx: x, dy: y, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 }
                },
            });
            assert_eq!(SendInput(3, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32), 3);
            let readiness_deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
            let mut stable = 0;
            while stable < 2 {
                pump_messages(|_| {});
                let foreground = GetForegroundWindow();
                let focused = windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus();
                assert!(std::time::Instant::now() < readiness_deadline,
                    "fixture activation timeout: expected top={top:?}/edit={edit:?}, actual foreground={foreground:?}/focus={focused:?}");
                stable = if foreground == top && focused == edit { stable + 1 } else { 0 };
                Sleep(10);
            }
            assert_ne!(SetWindowPos(top, HWND_NOTOPMOST, 0, 0, 0, 0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE), 0);
            let parent: u32 = std::env::var("CLIPCAT_SYNTHETIC_PARENT").unwrap().parse().unwrap();
            AllowSetForegroundWindow(parent);
            let tmp = dir.join("handles.tmp");
            std::fs::write(&tmp, format!("{} {}",top as usize,edit as usize)).unwrap();
            std::fs::rename(tmp,dir.join("handles")).unwrap();
            let until = std::time::Instant::now() + std::time::Duration::from_secs(20);
            let mut reset = false;
            let mut ctrl_v = 0;
            let mut last_state = String::new();
            loop {
                pump_messages(|msg| {
                    if matches!(msg.message, WM_KEYDOWN | WM_KEYUP | WM_SYSKEYDOWN | WM_SYSKEYUP) {
                        note_editor_event(format!("key({},{:#x},{:#x})", if msg.hwnd == edit { "edit" } else { "frame" }, msg.message, msg.wParam));
                    }
                    if msg.hwnd == edit && msg.message == WM_KEYDOWN && msg.wParam == b'V' as usize
                        && GetKeyState(VK_CONTROL as i32) < 0 {
                        ctrl_v += 1;
                    }
                });
                let mut buf = [0u16; 64];
                // Only this process inspects its own dedicated synthetic EDIT.
                let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
                let text = String::from_utf16_lossy(&buf[..n as usize]);
                let mut caret = POINT { x: 0, y: 0 };
                let caret_pos = (GetCaretPos(&mut caret) != 0).then_some((caret.x, caret.y));
                let mut gui: GUITHREADINFO = std::mem::zeroed();
                gui.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
                GetGUIThreadInfo(GetWindowThreadProcessId(top, null_mut()), &mut gui);
                let events = EDITOR_EVENTS.with(|events| events.borrow().iter().cloned().collect::<Vec<_>>().join(" "));
                let state = format!("active_frame={}, focused_frame={}, focus_null={}, gui_flags={:#x}, events={events}; reset={reset}, text={text:?}, foreground_is_target={}, edit_focused={}, caret={caret_pos:?}, edit_ctrl_v_down={ctrl_v}",
                    gui.hwndActive == top, gui.hwndFocus == top, gui.hwndFocus.is_null(), gui.flags,
                    GetForegroundWindow() == top, windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus() == edit);
                if state != last_state {
                    std::fs::write(dir.join("child-state"), &state).unwrap();
                    last_state = state;
                }
                if !reset && text == FIRST {
                    assert_eq!(windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus(), edit);
                    assert_ne!(SetWindowTextW(edit, wz("").as_ptr()), 0);
                    assert_eq!(GetWindowTextLengthW(edit), 0);
                    reset = true;
                    std::fs::write(dir.join("first-received-and-cleared"), []).unwrap();
                } else if reset && GetForegroundWindow() != top && !FRAME_ACTIVE.with(std::cell::Cell::get) {
                    if !dir.join("yielded-to-panel").exists() {
                        std::fs::write(dir.join("yielded-to-panel"), []).unwrap();
                    }
                } else if reset && text == SECOND {
                    assert_eq!(windows_sys::Win32::UI::Input::KeyboardAndMouse::GetFocus(), edit);
                    std::fs::write(dir.join("second-received"), []).unwrap();
                    break;
                }
                assert!(std::time::Instant::now() < until, "EDIT did not receive both tokens: {last_state}");
                Sleep(5);
            }
            DestroyWindow(top);
        }
    }

    /// Called inside the native clipboard round-trip test so its synthetic
    /// clipboard writes cannot race the test's image and rich-text writes.
    unsafe fn native_focus_roundtrip(owner: HWND) {
        use std::{
            process::Command,
            time::{Duration, Instant},
        };
        let dir = std::env::temp_dir().join(format!("clipcat-history-edit-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "platform::windows::clipboard_tests::synthetic_external_edit_fixture",
            ])
            .env(TARGET_ENV, &dir)
            .env("CLIPCAT_SYNTHETIC_PARENT", std::process::id().to_string())
            .spawn()
            .unwrap();
        struct Cleanup(std::process::Child, std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
                let _ = std::fs::remove_dir_all(&self.1);
            }
        }
        let mut child = Cleanup(child, dir);
        let wait = |name: &str| {
            let file = child.1.join(name);
            let until = Instant::now() + Duration::from_secs(8);
            while !file.exists() && Instant::now() < until {
                pump_messages(|_| {});
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(
                file.exists(),
                "external fixture timed out waiting for {name}: {}",
                std::fs::read_to_string(child.1.join("child-state")).unwrap_or_default()
            );
        };
        wait("handles");
        let ids = std::fs::read_to_string(child.1.join("handles")).unwrap();
        let mut ids = ids
            .split_whitespace()
            .map(|id| id.parse::<usize>().unwrap() as HWND);
        let top = ids.next().unwrap();
        let edit = ids.next().unwrap();
        assert_eq!(GetForegroundWindow(), top);
        let target = super::super::win_focus::PasteTarget::external().unwrap();
        assert_eq!(target.control_for_test(), edit);
        let sequence = set_clipboard_rich(owner, FIRST, None, true).unwrap()
            .acknowledge(&mut None, true).unwrap();
        // Direct output must preserve the control already in focus.
        let after_close = GetClipboardSequenceNumber();
        let original_owner = windows_sys::Win32::System::DataExchange::GetClipboardOwner();
        let first = submit_paste(target, false, Some(sequence));
        assert!(first.is_ok(), "first dispatch: {first:?}; captured={target:?}, verified_seq={sequence}, post_close_seq={after_close}, post_close_owner_is_fixture={}", original_owner == owner);
        wait("first-received-and-cleared");
        let panel = CreateWindowExW(
            0,
            wz("STATIC").as_ptr(),
            null(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            200,
            100,
            null_mut(),
            null_mut(),
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!panel.is_null());
        ShowWindow(panel, SW_SHOW);
        SetForegroundWindow(panel);
        SetFocus(panel);
        let previous = GetForegroundWindow();
        let own = super::super::win_focus::PasteTarget::external();
        assert_eq!(previous,panel);
        assert!(own.is_none());
        // A normal user chooses a history row after the editor has yielded to
        // the panel. Pump the parent and await the editor's own deactivation.
        wait("yielded-to-panel");
        let second = set_clipboard_rich(owner, SECOND, None, true).unwrap()
            .acknowledge(&mut None, true).unwrap();
        assert_ne!(sequence, second);
        let refused = submit_paste(target, false, Some(second));
        assert!(matches!(refused,Err(DispatchFailure::FocusChanged { .. })), "unexpected direct dispatch: {refused:?}");
        let restored = submit_paste(target, true, Some(second));
        assert!(
            restored.is_ok(),
            "restore captured EDIT after panel focus: {restored:?}; captured={target:?}; last child state={}",
            std::fs::read_to_string(child.1.join("child-state")).unwrap_or_default()
        );
        wait("second-received");
        DestroyWindow(panel);
        assert!(child.0.wait().unwrap().success());
    }

    /// Competing readers can hold the clipboard across every verification
    /// retry without replacing our data. Run inside the serialized round trip.
    unsafe fn reader_contended_write(owner: HWND, other: HWND) {
        use super::super::win_privacy::ClipboardIdentity;
        use std::sync::mpsc;
        let capture = |marker: &mut Option<ClipboardIdentity>| {
            read_clipboard_content(owner, || ClipboardIdentity::consume_open(marker))
        };
        let partial = RichFormats { html: Some("<b>same</b>".into()), rtf_b64: Some("!".into()) };
        for (formats, replaced_before_capture) in [(None, false), (Some(&partial), false), (None, true)] {
            // A partial rich write really produced text and HTML, but a verified
            // generation can only dispatch when all requested formats succeeded.
            if formats.is_some() {
                let partial = set_clipboard_rich(owner, "same synthetic text", formats, false).unwrap();
                let mut partial_marker = None;
                assert_eq!(partial.acknowledge(&mut partial_marker, true), None);
                assert!(capture(&mut partial_marker).is_none());
            }
            let write = set_clipboard_rich(owner, "same synthetic text", formats, false).unwrap();
            let (locked, acquired) = mpsc::sync_channel(0);
            let (release, released) = mpsc::channel();
            let reader = std::thread::spawn(move || {
                let reader_hwnd = CreateWindowExW(0, wz("STATIC").as_ptr(), null(), 0,
                    0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
                assert!(!reader_hwnd.is_null());
                let locked_clipboard = (0..20).any(|_| {
                    if OpenClipboard(reader_hwnd) != 0 { return true; }
                    Sleep(10);
                    false
                });
                assert!(locked_clipboard, "could not acquire the competing reader lock");
                assert_eq!(windows_sys::Win32::System::DataExchange::GetOpenClipboardWindow(), reader_hwnd);
                locked.send(()).unwrap();
                let _ = released.recv();
                assert_ne!(CloseClipboard(), 0);
                DestroyWindow(reader_hwnd);
            });
            acquired.recv().unwrap();
            let mut marker = None;
            assert_eq!(write.acknowledge(&mut marker, true), None, "unverified writes cannot dispatch");
            assert!(marker.is_some(), "successful writes must retain a pending capture receipt");
            let request = (GetClipboardSequenceNumber(), 8);
            let tick = |request, marker: &mut Option<ClipboardIdentity>| {
                poll_capture_lock(request, || OpenClipboard(owner) != 0,
                    || read_open_clipboard_content(|| ClipboardIdentity::consume_open(marker)))
            };
            let (retry, content) = tick(request, &mut marker);
            assert_eq!(retry, Some(request), "retain the sequence and epoch across contention");
            assert!(content.is_none());
            assert!(marker.is_some(), "a blocked read must preserve the receipt");
            release.send(()).unwrap();
            reader.join().unwrap();
            if !replaced_before_capture {
                let mut pending = retry;
                for _ in 0..30 {
                    let (retry, content) = tick(pending.unwrap(), &mut marker);
                    assert!(content.is_none(), "own content reached capture");
                    pending = retry;
                    if pending.is_none() { break; }
                    Sleep(TICK_MS);
                }
                assert_eq!(pending, None, "acquiring the lock completes the pending request");
                assert!(marker.is_none(), "consume the matching receipt once");
            }
            set_clipboard_rich(other, "same synthetic text", None, true).unwrap();
            assert!(matches!(capture(&mut marker),
                Some(CapturedClip::Text(text, _)) if text == "same synthetic text"));
            assert!(marker.is_none());
        }
    }

    unsafe fn overlapping_clipboard_notifications(owner: HWND, external: HWND) {
        use super::super::win_privacy::ClipboardIdentity;
        let mut observed = None;
        let mut marker = None;
        // Both changes precede handling the two notifications. Both handlers
        // therefore see the finalized second generation.
        let mut write = |token| set_clipboard_rich(owner, token, None, true).unwrap()
            .acknowledge(&mut marker, true).unwrap();
        let first = write("first synthetic selection");
        assert_ne!(first, write("second synthetic selection"));
        let mut capture = || read_clipboard_content(owner, || ClipboardIdentity::skip_notification(&mut observed, &mut marker));
        assert!(capture().is_none());
        assert!(capture().is_none());
        set_clipboard_rich(external, "second synthetic selection", None, true).unwrap();
        assert!(matches!(capture(), Some(CapturedClip::Text(text, _)) if text == "second synthetic selection"));
        assert!(capture().is_none());
    }

    /// Exercises actual Win32 allocation/ownership and format conversion. A
    /// message-only window owns the clipboard without presenting test UI.
    #[test]
    fn native_clipboard_roundtrips_text_png_and_dib() {
        let _serial = TEST_CLIPBOARD.lock().unwrap_or_else(|e| e.into_inner());
        unsafe {
            let hwnd = CreateWindowExW(0, wz("STATIC").as_ptr(), wz("ClipCat clipboard test").as_ptr(),
                0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
            assert!(!hwnd.is_null());
            struct Cleanup(HWND);
            impl Drop for Cleanup {
                fn drop(&mut self) {
                    unsafe {
                        if OpenClipboard(self.0) != 0 { EmptyClipboard(); CloseClipboard(); }
                        DestroyWindow(self.0);
                    }
                }
            }
            let _cleanup = Cleanup(hwnd);
            let formats = RichFormats { html: Some("<b>clip</b>".into()), rtf_b64: Some(b64_encode(b"{\\rtf1 clip}")) };
            let rich_seq = set_clipboard_rich(hwnd, "클립 text", Some(&formats), false).unwrap()
                .acknowledge(&mut None, true).unwrap();
            assert_eq!(rich_seq, GetClipboardSequenceNumber());
            match read_clipboard_content(hwnd, || false).unwrap() {
                CapturedClip::Text(text, rich) => {
                    assert_eq!(text, "클립 text");
                    assert_eq!(rich, Some(formats));
                }
                _ => panic!("text clip changed type"),
            }
            let mut pm = tiny_skia::Pixmap::new(3,2).unwrap();
            pm.fill(tiny_skia::Color::from_rgba8(40,80,120,255));
            let image = ClipImage::from_pixmap(&pm).unwrap();
            let before = GetClipboardSequenceNumber();
            let image_seq = set_clipboard_image(hwnd, &image).unwrap().acknowledge(&mut None, true).unwrap();
            assert_eq!(image_seq, GetClipboardSequenceNumber());
            assert_ne!(GetClipboardSequenceNumber(), before);
            match read_clipboard_content(hwnd, || false).unwrap() {
                CapturedClip::Image(captured) => assert_eq!(captured, image),
                _ => panic!("image clipboard was not captured"),
            }
            // Model a competing writer between the first close and the
            // receipt check. Opening for verification must not transfer ownership.
            let other = CreateWindowExW(0,wz("STATIC").as_ptr(),null(),0,0,0,0,0,
                HWND_MESSAGE,null_mut(),GetModuleHandleW(null()),null());
            assert!(!other.is_null());
            let superseded = set_clipboard_image(hwnd, &image).unwrap();
            let replaced_by = set_clipboard_rich(other, "synthetic replacement", None, true).unwrap()
                .acknowledge(&mut None, true).unwrap();
            assert_ne!(replaced_by, image_seq);
            let mut marker = None;
            assert_eq!(superseded.acknowledge(&mut marker, true), None);
            assert!(marker.is_none(), "do not acknowledge another window's clipboard");
            reader_contended_write(hwnd, other);
            overlapping_clipboard_notifications(hwnd, other);
            DestroyWindow(other);

            // A DIB-only producer such as a bitmap screenshot must work too.
            assert!(open_fixture_clipboard(hwnd));
            assert_ne!(EmptyClipboard(), 0);
            assert!(write_format(8, &image.to_dib().unwrap()));
            CloseClipboard();
            match read_clipboard_content(hwnd, || false).unwrap() {
                CapturedClip::Image(captured) => {
                    assert_eq!(captured.pixmap().unwrap().data(), pm.data())
                }
                _ => panic!("DIB-only clipboard was not captured"),
            }
            assert!(set_clipboard_rich(hwnd, "plain", None, true).is_some());
            match read_clipboard_content(hwnd, || false).unwrap() {
                CapturedClip::Text(text, rich) => { assert_eq!(text,"plain"); assert!(rich.is_none()); }
                _ => panic!("old image format survived text copy"),
            }
            for (name, value, expect_private) in [
                ("CanIncludeInClipboardHistory", 1u32, false),
                ("CanIncludeInClipboardHistory", 0, true),
                ("ExcludeClipboardContentFromMonitorProcessing", 1, true),
            ] {
                assert!(set_clipboard_rich(hwnd, "synthetic private", None, true).is_some());
                assert!(open_fixture_clipboard(hwnd));
                let atom = RegisterClipboardFormatW(wz(name).as_ptr());
                assert!(write_format(atom, &value.to_ne_bytes()));
                CloseClipboard();
                assert_eq!(read_clipboard_content(hwnd, || false).is_none(), expect_private);
            }

            // Full desktop injection is exercised on CI runners and opt-in
            // development desktops, with only the synthetic EDIT as its target.
            if std::env::var_os("GITHUB_ACTIONS").is_some()
                || std::env::var_os("CLIPCAT_TEST_DESKTOP").is_some() {
                native_focus_roundtrip(hwnd);
            }

        }
    }
}
