//! ClipCat library: the platform-agnostic core (rendering, system-font text,
//! sound, persistent state, the clipboard store/panel and the
//! [`pet::Pet`] simulation) plus the per-OS shells under [`platform`].
//!
//! The `clipcat` binary calls [`platform::run`]; `gen_icon` reuses
//! [`render::draw_icon_scaled`] to regenerate the embedded `.ico` asset.

pub mod ai_workbench;
pub mod accessibility;
pub mod brand_icon;
pub mod cat;
pub mod clip_image;
#[cfg(any(not(windows), feature = "portable"))]
mod capture_policy;
mod capture_boundary;
pub mod clipboard;
pub mod hotkey;
pub mod hunter_art;
pub mod hunter_motion;
pub mod i18n;
pub mod menu;
pub mod panel;
pub mod pet;
pub mod platform;
pub mod render;
pub mod sound;
pub mod state;
pub mod sysfont;
pub mod update;
pub mod viewport;

pub mod cat_picker;
pub mod paste_queue;
