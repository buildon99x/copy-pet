//! Platform backends. Exactly one is compiled:
//!
//! * **windows** — native Win32 layered window with per-pixel alpha and
//!   click-through, registered hotkeys and a Shell tray icon. The default
//!   on Windows and the release target.
//! * **portable** — `winit` + `softbuffer` window with OS registered hotkeys;
//!   settings are driven by keyboard shortcuts (no system tray — see ADR-0004).
//!   Used on macOS and Linux, and on Windows when the `portable` feature is
//!   enabled (so the portable path can be exercised on the development machine).
//!
//! Both expose a single `run()` entry point that owns the event loop.

#[cfg(all(windows, not(feature = "portable")))]
mod windows;
#[cfg(all(windows, not(feature = "portable")))]
mod win_accessibility;
#[cfg(all(windows, not(feature = "portable")))]
mod win_capture;
#[cfg(all(windows, not(feature = "portable")))]
mod win_output;
#[cfg(all(windows, not(feature = "portable")))]
pub use windows::run;

#[cfg(any(not(windows), feature = "portable"))]
mod portable;
#[cfg(any(not(windows), feature = "portable"))]
pub use portable::run;

// Windows sound playback (winmm `PlaySound`): shared by both Windows
// backends, since `windows` and `portable` are never compiled together.
#[cfg(windows)]
mod windows_sound;

// macOS helpers: Carbon shortcut registration on the main run loop,
// transparent CALayer presentation, native menus and LaunchAgent autostart.
#[cfg(all(any(not(windows), feature = "portable"), target_os = "macos"))]
mod mac_util;
#[cfg(all(any(not(windows), feature = "portable"), target_os = "macos"))]
mod mac_hotkey;
#[cfg(all(any(not(windows), feature = "portable"), target_os = "macos"))]
mod mac_present;
#[cfg(all(any(not(windows), feature = "portable"), target_os = "macos"))]
mod mac_menu;
#[cfg(all(any(not(windows), feature = "portable"), target_os = "macos"))]
mod mac_dialogs;
#[cfg(all(any(not(windows), feature = "portable"), target_os = "macos"))]
mod mac_autostart;
// caret-position read for the caret-anchored clipboard flyout (Win+V parity);
// geometry only, falls back to the mouse cursor.
#[cfg(all(any(not(windows), feature = "portable"), target_os = "macos"))]
mod mac_caret;
// rich-format clipboard read/write via NSPasteboard (ADR-0014): original
// HTML/RTF preserved on copy and restored on paste, the macOS half of Win+V
// parity. The portable watcher reads it; `set_clipboard` writes it.
#[cfg(all(any(not(windows), feature = "portable"), target_os = "macos"))]
mod mac_clipboard;

#[cfg(any(not(windows), feature = "portable"))]
mod registered_hotkey;

#[cfg(any(all(windows, not(feature = "portable")), target_os = "macos", test))]
mod flyout;

#[cfg(target_os = "macos")]
mod mac_paste;

#[cfg(windows)]
mod win_privacy;
#[cfg(all(windows, not(feature = "portable")))]
mod win_focus;

#[cfg(target_os = "linux")]
mod linux_clipboard;

#[cfg(all(windows, not(feature = "portable")))]
mod win_ocr;
#[cfg(all(windows, not(feature = "portable")))]
pub use win_ocr::worker as ocr_worker;

#[cfg(all(windows, not(feature = "portable")))]
mod win_ocr_preview;

mod app_catalog;
