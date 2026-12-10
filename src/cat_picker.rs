//! Explicit cat gallery. Static thumbnails and reduced preview frames avoid
//! retaining twelve detailed atlases; decoding is sequential and temporary.
//! Pet moves one compact asset bundle between the open picker and its closed
//! cache. Selection, preview mode, timing and geometry are always fresh UI state.
use crate::{
    cat::CatKind,
    hunter_art::CatArt,
    i18n::{self, Lang, PickerText},
    sysfont,
};
use std::time::Instant;
use tiny_skia::{Paint, Pixmap, PixmapPaint, Rect, Transform};

pub const WIDTH: f32 = 600.0;
pub const HEIGHT: f32 = 568.0;
const MODES: [(f32, f32, PickerText); 4] = [
    (12.0, 68.0, PickerText::Idle),
    (86.0, 72.0, PickerText::Copy),
    (164.0, 68.0, PickerText::Sleep),
    (238.0, 74.0, PickerText::Petting),
];

#[cfg(test)]
mod companion_tests {
    use super::*;
    #[test]
    fn affection_preview_uses_authored_poses_without_applying_and_stays_bounded() {
        for kind in CatKind::ALL {
            let mut picker = CatPicker::new(kind);
            picker.preview_mode(3);
            assert_eq!(
                picker.frame(),
                16,
                "preview begins with authored eye contact"
            );
            picker.started = Instant::now()
                - std::time::Duration::from_secs_f32(kind.affection_duration() * 0.55);
            assert_eq!(picker.frame(), 18);
            assert!(
                picker.assets.preview.get(picker.frame()).is_some(),
                "the displayed pose is cached"
            );
            assert!(
                picker
                    .assets
                    .preview
                    .iter()
                    .map(|p| p.data().len())
                    .sum::<usize>()
                    < 1024 * 1024
            );
            picker.started = Instant::now() - std::time::Duration::from_secs(2);
            assert_eq!(
                picker.frame(),
                0,
                "preview settles instead of demanding attention forever"
            );
            assert!(matches!(picker.click(270.0, 540.0), Action::None));
            assert_eq!(picker.selected, kind);
        }
    }
}
#[derive(Clone, Copy)]
pub enum Action {
    None,
    Apply(CatKind),
    Close,
}
pub struct CatPicker {
    pub selected: CatKind,
    assets: PickerAssets,
    mode: u8,
    started: Instant,
    pub previous_size: (f32, f32),
}
/// Pixels only: twelve thumbnails and one replaceable reduced preview kind.
/// No detailed atlas or gallery interaction state survives a close here.
pub(crate) struct PickerAssets {
    thumbnails: Vec<Pixmap>,
    preview: Vec<Pixmap>,
    preview_kind: Option<CatKind>,
}
impl PickerAssets {
    fn new() -> Self {
        let thumbnails = CatKind::ALL
            .into_iter()
            .map(|kind| {
                let mut pm = Pixmap::new(96, 72).unwrap();
                if let Ok(art) = CatArt::load_thumbnail(kind) {
                    art.draw(
                        &mut pm,
                        0,
                        Transform::from_translate(0.0, -56.0).post_scale(0.4, 0.4),
                    );
                }
                pm
            })
            .collect();
        Self {
            thumbnails,
            preview: Vec::new(),
            preview_kind: None,
        }
    }
    fn ensure_preview(&mut self, kind: CatKind) {
        if self.preview_kind == Some(kind) {
            return;
        }
        self.preview.clear();
        self.preview_kind = None;
        if let Ok(art) = CatArt::load_preview(kind) {
            for frame in 0..crate::hunter_art::FRAME_COUNT {
                let mut pm = Pixmap::new(120, 90).unwrap();
                art.draw(
                    &mut pm,
                    frame,
                    Transform::from_translate(0.0, -56.0).post_scale(0.5, 0.5),
                );
                self.preview.push(pm);
            }
            self.preview_kind = Some(kind);
        }
    }
    #[cfg(test)]
    pub(crate) fn cache_bytes(&self) -> usize {
        self.thumbnails
            .iter()
            .chain(self.preview.iter())
            .map(|pm| pm.data().len())
            .sum()
    }
}
impl CatPicker {
    pub fn mode(&self) -> u8 {
        self.mode
    }
    pub fn new(selected: CatKind) -> Self {
        Self::with_assets(selected, PickerAssets::new())
    }
    pub(crate) fn with_cached_assets(selected: CatKind, assets: Option<PickerAssets>) -> Self {
        Self::with_assets(selected, assets.unwrap_or_else(PickerAssets::new))
    }
    fn with_assets(selected: CatKind, mut assets: PickerAssets) -> Self {
        assets.ensure_preview(selected);
        Self {
            selected,
            assets,
            mode: 0,
            started: Instant::now(),
            previous_size: (0.0, 0.0),
        }
    }
    pub(crate) fn into_assets(self) -> PickerAssets {
        self.assets
    }
    #[cfg(test)]
    pub(crate) fn cache_bytes(&self) -> usize {
        self.assets.cache_bytes()
    }
    fn select(&mut self, kind: CatKind) {
        self.selected = kind;
        self.mode = 0;
        self.started = Instant::now();
        self.assets.ensure_preview(kind);
    }
    pub fn navigate(&mut self, delta: isize) {
        let current = CatKind::ALL
            .iter()
            .position(|kind| *kind == self.selected)
            .unwrap_or(0) as isize;
        let next = (current + delta).rem_euclid(CatKind::ALL.len() as isize) as usize;
        self.select(CatKind::ALL[next]);
    }
    pub fn preview_mode(&mut self, mode: u8) {
        self.mode = mode.min(3);
        self.started = Instant::now();
    }
    pub fn frame(&self) -> usize {
        match self.mode {
            1 => {
                let progress = self.started.elapsed().as_secs_f32() / self.selected.copy_duration();
                if progress < 1.0 {
                    self.selected.frame(Some(progress), 0.0, 0.0, 0.0)
                } else {
                    0
                }
            }
            2 => 15,
            3 => {
                let elapsed = self.started.elapsed().as_secs_f32();
                if elapsed < self.selected.affection_duration() {
                    self.selected.affection_frame(elapsed)
                } else {
                    0
                }
            }
            _ => 0,
        }
    }
    pub fn click(&mut self, x: f32, y: f32) -> Action {
        if (50.0..374.0).contains(&y) && (12.0..588.0).contains(&x) {
            let col = ((x - 12.0) / 144.0) as usize;
            let row = ((y - 50.0) / 108.0) as usize;
            if let Some(kind) = CatKind::ALL.get(row * 4 + col) {
                self.select(*kind);
            }
        }
        if (528.0..558.0).contains(&y) {
            if let Some(mode) = MODES
                .iter()
                .position(|(left, width, _)| (*left..left + width).contains(&x))
            {
                self.preview_mode(mode as u8);
            }
            if (318.0..496.0).contains(&x) {
                return Action::Apply(self.selected);
            }
            if (502.0..588.0).contains(&x) {
                return Action::Close;
            }
        }
        Action::None
    }
    pub fn draw(&self, pm: &mut Pixmap, origin: (f32, f32), lang: Lang) {
        self.draw_scaled(pm, origin, lang, 1.0);
    }
    /// Gallery text is rasterized at backing density; thumbnail caches stay bounded.
    pub fn draw_scaled(&self, pm: &mut Pixmap, origin: (f32, f32), lang: Lang, density: f32) {
        let ts = Transform::from_translate(origin.0, origin.1).post_scale(density, density);
        let rect = |pm: &mut Pixmap, x, y, w, h, color: (u8, u8, u8, u8)| {
            let mut paint = Paint::default();
            paint.set_color_rgba8(color.0, color.1, color.2, color.3);
            if w > 8.0 && h > 8.0 {
                if let Some(path) = crate::render::round_rect(x, y, w, h, 8.0) {
                    pm.fill_path(&path, &paint, tiny_skia::FillRule::Winding, ts, None);
                }
            } else {
                pm.fill_rect(Rect::from_xywh(x, y, w, h).unwrap(), &paint, ts, None);
            }
        };
        let text = |pm: &mut Pixmap, s: &str, x, y, px| {
            sysfont::draw(pm, s, x, y, px, (67, 62, 57, 255), ts)
        };
        rect(pm, 0.0, 0.0, WIDTH, HEIGHT, (250, 248, 244, 255));
        text(pm, i18n::picker(lang, PickerText::Title), 16.0, 12.0, 2.0);
        text(pm, i18n::picker(lang, PickerText::Hint), 16.0, 33.0, 1.55);
        for (i, kind) in CatKind::ALL.into_iter().enumerate() {
            let x = 12.0 + (i % 4) as f32 * 144.0;
            let y = 50.0 + (i / 4) as f32 * 108.0;
            if kind == self.selected {
                rect(pm, x, y, 138.0, 102.0, (84, 72, 58, 255));
                rect(pm, x + 2.0, y + 2.0, 134.0, 98.0, (210, 228, 241, 255));
            } else {
                rect(pm, x, y, 138.0, 102.0, (238, 235, 229, 255));
            }
            pm.draw_pixmap(
                0,
                0,
                self.assets.thumbnails[i].as_ref(),
                &PixmapPaint::default(),
                Transform::from_translate(x + 21.0, y).post_concat(ts),
                None,
            );
            let (a, b) = sysfont::wrap_two(kind.name(lang), 1.6, 128.0);
            text(pm, &a, x + 5.0, y + 75.0, 1.6);
            text(pm, &b, x + 5.0, y + 88.0, 1.6);
        }
        if let Some(frame) = self.assets.preview.get(self.frame()) {
            pm.draw_pixmap(
                0,
                0,
                frame.as_ref(),
                &PixmapPaint::default(),
                Transform::from_translate(14.0, 405.0).post_concat(ts),
                None,
            );
        }
        text(pm, self.selected.name(lang), 148.0, 382.0, 2.15);
        text(
            pm,
            i18n::picker(lang, PickerText::Appearance),
            148.0,
            407.0,
            1.3,
        );
        let (a, b) = sysfont::wrap_two(self.selected.description(lang), 1.65, 430.0);
        text(pm, &a, 148.0, 424.0, 1.65);
        text(pm, &b, 148.0, 440.0, 1.65);
        text(
            pm,
            i18n::picker(lang, PickerText::Persona),
            148.0,
            464.0,
            1.3,
        );
        let (a, b) = sysfont::wrap_two(self.selected.persona(lang), 1.65, 430.0);
        text(pm, &a, 148.0, 481.0, 1.65);
        text(pm, &b, 148.0, 497.0, 1.65);
        for (x, w, label) in MODES.into_iter().chain([
            (318.0, 178.0, PickerText::Apply),
            (502.0, 86.0, PickerText::Close),
        ]) {
            rect(
                pm,
                x,
                528.0,
                w,
                30.0,
                if matches!(label, PickerText::Apply) {
                    (202, 225, 206, 255)
                } else if MODES.iter().position(|(left, _, _)| *left == x)
                    == Some(self.mode as usize)
                {
                    (205, 224, 240, 255)
                } else {
                    (226, 223, 216, 255)
                },
            );
            let label = i18n::picker(lang, label);
            if MODES.iter().position(|(left, _, _)| *left == x) == Some(self.mode as usize) {
                rect(pm, x + 6.0, 553.0, w - 12.0, 2.0, (84, 72, 58, 255));
            }
            let label_width = sysfont::measure(label, 1.7);
            text(pm, label, x + (w - label_width) / 2.0, 537.0, 1.7);
        }
    }
}
