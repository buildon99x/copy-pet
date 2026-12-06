//! Drawing the selected illustrated cat, particles,
//! toasts, the copy-event fish and the clipboard panel.
//! Cached illustrated pet frames and vector UI via tiny-skia on a 240x256
//! logical pet canvas (the panel canvas is larger), with a global pet scale.

use crate::clipboard::ClipStore;
use crate::i18n::{self, t, Lang, Msg};
use crate::panel as pl;
use crate::panel::Panel;
use crate::sysfont;
use tiny_skia::{
    FillRule, FilterQuality, LineCap, LineJoin, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    Rect, Stroke, Transform,
};

pub const CANVAS_W: f32 = 240.0;
pub const CANVAS_H: f32 = 256.0;

/// Stable labeled controls use the cat's existing clear top margin.
pub const COMPANION_BUTTONS: [(f32, f32); 2] = [(8.0, 106.0), (122.0, 110.0)];
pub fn companion_button_at(x: f32, y: f32) -> Option<usize> {
    if !(6.0..36.0).contains(&y) { return None; }
    COMPANION_BUTTONS.iter().position(|(left, width)| (*left..left+width).contains(&x))
}

// palette
const OUTLINE: (u8, u8, u8, u8) = (84, 72, 58, 255);
const TEXT: (u8, u8, u8, u8) = (84, 72, 58, 255);
// Secondary copy remains readable on search, selected-row and card backgrounds.
const TEXT_DIM: (u8, u8, u8, u8) = (105, 97, 87, 255);
const FISH_BLUE: (u8, u8, u8) = (108, 160, 220);
const ROW_SEL: (u8, u8, u8, u8) = (208, 228, 248, 200);
const ROW_HOVER: (u8, u8, u8, u8) = (226, 238, 250, 150);
const PIN_GOLD: (u8, u8, u8, u8) = (242, 201, 76, 255);

#[derive(Clone, Copy)]
pub enum ParticleKind {
    Heart,
    Zzz,
    Sparkle,
}

#[derive(Clone)]
pub struct Particle {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub life: f32, // 1 -> 0
    pub kind: ParticleKind,
    pub size: f32,
    pub spin: f32,
}

// ---- copy-event fish ---------------------------------------------------------

/// Identifies the app a clip was copied from, drawn on the fish the cat eats.
/// `icon` (when the backend could extract one) is a small premultiplied
/// pixmap; otherwise a colored letter badge is used.
pub struct Badge {
    pub letter: char,
    pub color: (u8, u8, u8),
    pub icon: Option<Pixmap>,
}

const BADGE_PALETTE: [(u8, u8, u8); 8] = [
    (108, 160, 220), // blue
    (126, 201, 110), // green
    (240, 148, 86),  // orange
    (199, 128, 232), // purple
    (240, 98, 146),  // pink
    (96, 196, 201),  // teal
    (242, 201, 76),  // gold
    (146, 156, 222), // periwinkle
];

/// Stable per-app color (FNV-1a over the name into the badge palette); shared
/// by the fish badge and the panel rows so an app always shows the same color.
pub fn source_color(name: &str) -> (u8, u8, u8) {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    BADGE_PALETTE[(h as usize) % BADGE_PALETTE.len()]
}

impl Badge {
    pub fn from_source(source: Option<&str>) -> Badge {
        let Some(name) = source.filter(|s| !s.is_empty()) else {
            return Badge {
                letter: '*',
                color: FISH_BLUE,
                icon: None,
            };
        };
        let letter = name
            .chars()
            .find(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_uppercase())
            .unwrap_or('*');
        Badge {
            letter,
            color: source_color(name),
            icon: None,
        }
    }

    /// Attaches a real app icon from straight-alpha RGBA pixels (size x size).
    pub fn set_icon_rgba(&mut self, size: u32, rgba: &[u8]) {
        if size == 0 || rgba.len() != (size * size * 4) as usize {
            return;
        }
        // premultiply for tiny-skia
        let mut data = rgba.to_vec();
        for px in data.chunks_exact_mut(4) {
            let a = px[3] as u32;
            px[0] = ((px[0] as u32 * a) / 255) as u8;
            px[1] = ((px[1] as u32 * a) / 255) as u8;
            px[2] = ((px[2] as u32 * a) / 255) as u8;
        }
        self.icon = Pixmap::from_vec(
            data,
            tiny_skia::IntSize::from_wh(size, size).unwrap(),
        );
    }
}

/// Where/how to draw the in-flight fish this frame (cat-local coords).
pub struct FishView<'a> {
    pub x: f32,
    pub y: f32,
    pub rot: f32, // degrees
    pub scale: f32,
    pub badge: &'a Badge,
}

pub struct Scene<'a> {
    /// Owned selected-character cache and its event-timeline frame.
    pub cat_art: &'a crate::hunter_art::CatArt,
    pub hunter_frame: usize,
    pub capture_paused: bool,
    pub paw_l: f32,
    pub paw_r: f32,
    pub blink: f32,
    pub happy: f32,
    pub sleep: f32,
    pub excite: f32,
    pub squash: f32,
    pub breath: f32,
    pub tail_phase: f32,
    pub mouth_open: f32,
    pub particles: &'a [Particle],
    pub fish: Option<FishView<'a>>,
    pub toast: Option<(&'a str, f32)>,
    /// First-run companion gesture guidance shown above the cat until
    /// the user opens the panel for the first time; `None` afterwards.
    pub hotkey_hint: Option<&'a str>,
    pub companion_controls: bool,
    pub companion_hover: Option<usize>,
    pub lang: Lang,
    /// Top-left of the cat canvas inside the window canvas (non-zero when
    /// the clipboard panel is open).
    pub origin: (f32, f32),
}

// ---- small helpers --------------------------------------------------------

fn paint(c: (u8, u8, u8, u8)) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color_rgba8(c.0, c.1, c.2, c.3);
    p.anti_alias = true;
    p
}

fn fade(c: (u8, u8, u8, u8), a: f32) -> (u8, u8, u8, u8) {
    (c.0, c.1, c.2, (c.3 as f32 * a.clamp(0.0, 1.0)) as u8)
}

fn oval(cx: f32, cy: f32, rx: f32, ry: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.push_oval(Rect::from_xywh(cx - rx, cy - ry, rx * 2.0, ry * 2.0)?);
    pb.finish()
}

pub(crate) fn round_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
    let k = 0.5523 * r;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + k, y, x + w, y + r - k, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + k, x + w - r + k, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - k, y + h, x, y + h - r + k, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
    pb.close();
    pb.finish()
}

struct Cv<'a> {
    pm: &'a mut Pixmap,
    ts: Transform, // global scale (and cat origin where applicable)
}

impl<'a> Cv<'a> {
    fn fill(&mut self, p: &Option<Path>, c: (u8, u8, u8, u8)) {
        self.fill_t(p, c, Transform::identity());
    }
    fn fill_t(&mut self, p: &Option<Path>, c: (u8, u8, u8, u8), t: Transform) {
        if let Some(p) = p {
            self.pm
                .fill_path(p, &paint(c), FillRule::Winding, t.post_concat(self.ts), None);
        }
    }
    fn stroke(&mut self, p: &Option<Path>, c: (u8, u8, u8, u8), w: f32) {
        self.stroke_t(p, c, w, Transform::identity());
    }
    /// Fill then stroke the same path — the outlined-shape pattern repeated all
    /// over `draw_fish`. Equivalent to `fill_t` + `stroke_t`.
    fn filled(
        &mut self,
        p: &Option<Path>,
        fill: (u8, u8, u8, u8),
        outline: (u8, u8, u8, u8),
        w: f32,
        t: Transform,
    ) {
        self.fill_t(p, fill, t);
        self.stroke_t(p, outline, w, t);
    }
    fn stroke_t(&mut self, p: &Option<Path>, c: (u8, u8, u8, u8), w: f32, t: Transform) {
        if let Some(p) = p {
            let stroke = Stroke {
                width: w,
                line_cap: LineCap::Round,
                line_join: LineJoin::Round,
                ..Default::default()
            };
            self.pm
                .stroke_path(p, &paint(c), &stroke, t.post_concat(self.ts), None);
        }
    }
    /// Text via the system font (tofu-box fallback; see [`crate::sysfont`]).
    fn ui_text(&mut self, s: &str, x: f32, y: f32, px: f32, c: (u8, u8, u8, u8)) {
        sysfont::draw(self.pm, s, x, y, px, c, self.ts);
    }
    /// Faux-bold UI text: a horizontal double-strike. The glyph advance is
    /// unchanged, so callers can still measure it like normal text. Used to
    /// emphasize the start of a clip row.
    fn ui_text_bold(&mut self, s: &str, x: f32, y: f32, px: f32, c: (u8, u8, u8, u8)) {
        sysfont::draw(self.pm, s, x, y, px, c, self.ts);
        sysfont::draw(self.pm, s, x + px * 0.35, y, px, c, self.ts);
    }
    fn line(&mut self, pts: &[(f32, f32)], c: (u8, u8, u8, u8), w: f32) {
        let mut pb = PathBuilder::new();
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(*x, *y);
            } else {
                pb.line_to(*x, *y);
            }
        }
        self.stroke(&pb.finish(), c, w);
    }
}

// ---- main render ----------------------------------------------------------

/// Soft background colour for the portable backend's opaque "card".
pub const CARD_BG: (u8, u8, u8, u8) = (216, 231, 246, 255);

/// Render onto a fully transparent canvas — the native layered-window backend,
/// where transparent pixels let the desktop show through and are click-through.
pub fn render(pm: &mut Pixmap, sc: &Scene, scale: f32) {
    pm.fill(tiny_skia::Color::TRANSPARENT);
    draw_scene(pm, sc, scale, 1.0);
}

/// Render onto an opaque rounded "card" — used by the portable backend, whose
/// pixel buffer (softbuffer) cannot carry per-pixel alpha to the compositor.
pub fn render_card(pm: &mut Pixmap, sc: &Scene, scale: f32) {
    pm.fill(tiny_skia::Color::from_rgba8(
        CARD_BG.0, CARD_BG.1, CARD_BG.2, CARD_BG.3,
    ));
    let w = pm.width() as f32;
    let h = pm.height() as f32;
    {
        let mut cv = Cv {
            pm,
            ts: Transform::identity(),
        };
        // subtle inset frame so the window reads as a tidy little widget
        let frame = round_rect(3.0, 3.0, w - 6.0, h - 6.0, 14.0);
        cv.stroke(&frame, (255, 255, 255, 150), 3.0);
        cv.stroke(&frame, fade(OUTLINE, 0.30), 1.5);
    }
    draw_scene(pm, sc, scale, 1.0);
}

/// Rasterizes at native backing density, including text before glyph lookup.
pub fn render_at_density(pm: &mut Pixmap, sc: &Scene, scale: f32, density: f32) {
    pm.fill(tiny_skia::Color::TRANSPARENT);
    draw_scene(pm, sc, scale, density);
}

fn draw_scene(pm: &mut Pixmap, sc: &Scene, scale: f32, density: f32) {
    let mut cv = Cv {
        pm,
        // origin is in physical pixels (the cat block's top-left in the union
        // canvas); translate after the scale so only the cat is scaled.
        ts: Transform::from_scale(scale, scale).post_translate(sc.origin.0, sc.origin.1)
            .post_scale(density, density),
    };

    // One cached illustrated character, with a brief copy-event compression.
    let squash = 1.0 - 0.035 * sc.squash;
    let pose = Transform::from_translate(0.0, 232.0)
        .pre_scale(1.0, squash)
        .pre_translate(0.0, -232.0);
    sc.cat_art.draw(cv.pm, sc.hunter_frame, pose.post_concat(cv.ts));
    if sc.capture_paused {
        let badge = round_rect(204.0, 230.0, 24.0, 20.0, 7.0);
        cv.fill(&badge, (250, 247, 242, 255));
        cv.stroke(&badge, OUTLINE, 1.5);
        cv.fill(&round_rect(211.0, 235.0, 3.0, 10.0, 1.0), OUTLINE);
        cv.fill(&round_rect(218.0, 235.0, 3.0, 10.0, 1.0), OUTLINE);
    }

    // in-flight fish (over the cat, under particles/toast)
    if let Some(f) = &sc.fish {
        draw_fish(&mut cv, f);
    }

    // particles
    for p in sc.particles {
        draw_particle(&mut cv, p);
    }

    if sc.companion_controls {
        for (index, (x, width)) in COMPANION_BUTTONS.into_iter().enumerate() {
            let button = round_rect(x, 6.0, width, 30.0, 10.0);
            cv.fill(&button, if sc.companion_hover == Some(index) {
                (224, 232, 238, 255)
            } else if index == 0 { (250, 240, 222, 255) } else { (237, 243, 249, 255) });
            cv.stroke(&button, fade(OUTLINE, 0.65), 1.2);
            let label = t(sc.lang, if index == 0 { Msg::CompanionChoose } else { Msg::CompanionClipboard });
            let width = sysfont::measure(label, 1.75);
            cv.ui_text(label, x + (COMPANION_BUTTONS[index].1-width)/2.0, 14.0, 1.75, TEXT);
        }
    }

    // toast pill. Clamp the pill to the canvas and truncate the text to fit,
    // mirroring the hotkey-hint block below — a long toast (e.g. the macOS
    // "enable Accessibility" instruction or a hotkey fallback notice) would
    // otherwise compute a negative x and render off-screen / unreadable.
    if let Some((text, a)) = sc.toast {
        if a > 0.01 {
            let w = (sysfont::measure(text, 2.0) + 20.0).min(CANVAS_W - 8.0);
            let x = (CANVAS_W - w) / 2.0;
            let label = sysfont::truncate_to_width(text, 2.0, w - 20.0);
            let pill = round_rect(x, 62.0, w, 20.0, 9.0);
            cv.fill(&pill, fade((255, 233, 168, 255), a));
            cv.stroke(&pill, fade(OUTLINE, a), 2.0);
            cv.ui_text(&label, x + 10.0, 65.0, 2.0, fade(TEXT, a));
        }
    }

    // First-run gesture guidance beneath the persistent entry controls.
    // Only shown while the panel is closed, so `cv` here is scale-only (origin
    // is (0,0)) and these are window coordinates.
    if let Some(hint) = sc.hotkey_hint {
        let w = (sysfont::measure(hint, 1.5) + 12.0).min(CANVAS_W - 8.0);
        let x = (CANVAS_W - w) / 2.0;
        let label = sysfont::truncate_to_width(hint, 1.5, w - 12.0);
        // Native companions float over arbitrary desktops, including dark ones.
        let caption = round_rect(x, 41.0, w, 21.0, 8.0);
        cv.fill(&caption, (250,247,242,255));
        cv.stroke(&caption, fade(OUTLINE,0.45), 1.0);
        cv.ui_text(&label, x + 6.0, 44.0, 1.5, TEXT_DIM);
    }
}

fn lighten(c: (u8, u8, u8), f: f32) -> (u8, u8, u8, u8) {
    let l = |v: u8| (v as f32 + (255.0 - v as f32) * f) as u8;
    (l(c.0), l(c.1), l(c.2), 255)
}

fn darken(c: (u8, u8, u8), f: f32) -> (u8, u8, u8, u8) {
    let d = |v: u8| (v as f32 * (1.0 - f)) as u8;
    (d(c.0), d(c.1), d(c.2), 255)
}

fn draw_fish(cv: &mut Cv, f: &FishView) {
    let s_at = Transform::from_translate(f.x, f.y)
        .pre_scale(f.scale, f.scale)
        .pre_translate(-f.x, -f.y);
    let t = Transform::from_rotate_at(f.rot, f.x, f.y).pre_concat(s_at);
    let (x, y) = (f.x, f.y);

    let body_c = lighten(f.badge.color, 0.35);
    let dark_c = darken(f.badge.color, 0.18);

    // tail (two-lobe fin at the right/back)
    {
        let mut pb = PathBuilder::new();
        pb.move_to(x + 12.0, y);
        pb.line_to(x + 24.0, y - 9.0);
        pb.quad_to(x + 20.0, y, x + 24.0, y + 9.0);
        pb.close();
        let tail = pb.finish();
        cv.filled(&tail, dark_c, OUTLINE, 2.4, t);
    }
    // body
    let body = oval(x, y, 16.0, 10.0);
    cv.filled(&body, body_c, OUTLINE, 2.6, t);
    // top fin
    {
        let mut pb = PathBuilder::new();
        pb.move_to(x - 4.0, y - 9.0);
        pb.quad_to(x + 1.0, y - 15.0, x + 7.0, y - 8.5);
        let fin = pb.finish();
        cv.filled(&fin, dark_c, OUTLINE, 2.2, t);
    }
    // eye
    cv.fill_t(&oval(x - 10.0, y - 2.5, 1.9, 1.9), OUTLINE, t);

    // badge: real app icon if present, else letter chip
    if let Some(icon) = &f.badge.icon {
        let size = 13.0;
        let chip = round_rect(x - size / 2.0 - 1.5, y - size / 2.0 - 1.5, size + 3.0, size + 3.0, 4.0);
        cv.filled(&chip, (255, 255, 255, 235), fade(OUTLINE, 0.7), 1.6, t);
        let k = size / icon.width() as f32;
        let it = t
            .post_concat(cv.ts)
            .pre_translate(x - size / 2.0, y - size / 2.0)
            .pre_scale(k, k);
        let pp = PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        };
        cv.pm.draw_pixmap(0, 0, icon.as_ref(), &pp, it, None);
    } else {
        let chip = oval(x + 1.0, y + 0.5, 7.0, 7.0);
        cv.filled(&chip, (255, 255, 255, 235), fade(OUTLINE, 0.7), 1.6, t);
        // the letter stays upright inside the round chip while the fish
        // rotates (sysfont rasterizes under scale+translate transforms only)
        let px = 1.6 * f.scale;
        let s = cv.ts.sx;
        let label = f.badge.letter.to_string();
        let lw = sysfont::measure(&label, px);
        let mut center = [tiny_skia::Point::from_xy(x + 1.0, y + 0.5)];
        t.post_concat(cv.ts).map_points(&mut center);
        let ts = Transform::from_scale(s, s)
            .post_translate(center[0].x - lw * s / 2.0, center[0].y - 3.5 * px * s);
        sysfont::draw(cv.pm, &label, 0.0, 0.0, px, TEXT, ts);
    }
}

fn star_path(cx: f32, cy: f32, r: f32, rot: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for i in 0..10 {
        let rr = if i % 2 == 0 { r } else { r * 0.45 };
        let a = rot + i as f32 * std::f32::consts::PI / 5.0 - std::f32::consts::FRAC_PI_2;
        let (x, y) = (cx + rr * a.cos(), cy + rr * a.sin());
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    pb.finish()
}

fn heart_path(cx: f32, cy: f32, s: f32) -> Option<Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy + s * 1.05);
    pb.cubic_to(cx - s * 1.6, cy - s * 0.1, cx - s * 0.85, cy - s * 1.2, cx, cy - s * 0.35);
    pb.cubic_to(cx + s * 0.85, cy - s * 1.2, cx + s * 1.6, cy - s * 0.1, cx, cy + s * 1.05);
    pb.close();
    pb.finish()
}

fn draw_particle(cv: &mut Cv, p: &Particle) {
    let a = p.life.clamp(0.0, 1.0);
    match p.kind {
        ParticleKind::Heart => {
            cv.fill(&heart_path(p.x, p.y, p.size), fade((240, 98, 146, 255), a));
        }
        ParticleKind::Sparkle => {
            let mut pb = PathBuilder::new();
            let (s1, s2) = (p.size, p.size * 0.38);
            pb.move_to(p.x, p.y - s1);
            pb.quad_to(p.x + s2 * 0.4, p.y - s2 * 0.4, p.x + s1, p.y);
            pb.quad_to(p.x + s2 * 0.4, p.y + s2 * 0.4, p.x, p.y + s1);
            pb.quad_to(p.x - s2 * 0.4, p.y + s2 * 0.4, p.x - s1, p.y);
            pb.quad_to(p.x - s2 * 0.4, p.y - s2 * 0.4, p.x, p.y - s1);
            pb.close();
            cv.fill(&pb.finish(), fade((255, 245, 200, 255), a));
        }
        ParticleKind::Zzz => {
            let px = 1.6 + (1.0 - a) * 1.4;
            sysfont::draw(
                cv.pm,
                "Z",
                p.x,
                p.y,
                px,
                fade((122, 156, 201, 255), a),
                cv.ts,
            );
        }
    }
}

// ---- clipboard panel --------------------------------------------------------

pub(crate) const EDITOR_FONT: f32 = 1.8;

/// The existing single-line editor viewport, also used by the selection overlay.
/// A caret override keeps arbitrary Unicode caret positions visible; normal
/// append-only rendering retains the original trailing-text window.
pub(crate) struct EditorTextLayout<'a> {
    pub viewport: pl::Rect,
    pub text_x: f32,
    pub text_y: f32,
    pub visible: &'a str,
    pub start: usize,
    pub end: usize,
    pub source_label: Option<String>,
    pub source_width: f32,
}
impl EditorTextLayout<'_> {
    pub fn x_at(&self, index: usize) -> f32 {
        let index = index.clamp(self.start, self.end) - self.start;
        let byte = self
            .visible
            .char_indices()
            .nth(index)
            .map_or(self.visible.len(), |(byte, _)| byte);
        self.text_x + sysfont::measure(&self.visible[..byte], EDITOR_FONT)
    }
}
pub(crate) fn editor_text_layout(panel: &Panel, caret: Option<usize>) -> EditorTextLayout<'_> {
    let l = panel.active_layout();
    let source_label = panel
        .source
        .as_ref()
        .filter(|_| panel.tag_edit.is_none())
        .map(|source| sysfont::truncate_to_width(source, 1.4, 90.0));
    let source_width = source_label
        .as_ref()
        .map_or(0.0, |label| sysfont::measure(label, 1.4) + 18.0);
    let text_x = l.search_x
        + 23.0
        + if source_label.is_some() {
            source_width + 4.0
        } else {
            0.0
        };
    let text_y = l.search_y + (l.search_h - 7.0 * EDITOR_FONT) / 2.0;
    let right = l.search_x + l.search_w - 8.0;
    let viewport = pl::Rect {
        x: text_x - 3.0,
        y: l.search_y + 2.0,
        w: (right - text_x + 3.0).max(0.0),
        h: (l.search_h - 4.0).max(0.0),
    };
    let query = panel
        .tag_edit
        .as_ref()
        .map_or(panel.query.as_str(), |(_, draft)| draft.as_str());
    // UI entry points already cap searches at 60 and drafts at 256 scalars.
    // Keep geometry bounded even when offline callers construct larger drafts.
    let bounded = query
        .char_indices()
        .nth(256)
        .map_or(query.len(), |(byte, _)| byte);
    let query = &query[..bounded];
    let len = query.chars().count();
    let caret = caret.unwrap_or(len).min(len);
    let caret_byte = query
        .char_indices()
        .nth(caret)
        .map_or(query.len(), |(byte, _)| byte);
    let available = (right - text_x - 6.0).max(0.0);
    let mut start = 0;
    let mut start_byte = 0;
    let mut width = sysfont::measure(&query[..caret_byte], EDITOR_FONT);
    while start < caret && width > available {
        let next = start_byte + query[start_byte..].chars().next().unwrap().len_utf8();
        width = (width - sysfont::measure(&query[start_byte..next], EDITOR_FONT)).max(0.0);
        start_byte = next;
        start += 1;
    }
    let mut end = caret;
    let mut end_byte = caret_byte;
    for c in query[caret_byte..].chars() {
        let next = end_byte + c.len_utf8();
        let advance = sysfont::measure(&query[end_byte..next], EDITOR_FONT);
        if width + advance > available {
            break;
        }
        width += advance;
        end += 1;
        end_byte = next;
    }
    EditorTextLayout {
        viewport,
        text_x,
        text_y,
        visible: &query[start_byte..end_byte],
        start,
        end,
        source_label,
        source_width,
    }
}

/// Everything the panel needs to draw one frame.
pub struct PanelView<'a> {
    pub panel: &'a Panel,
    pub store: &'a ClipStore,
    pub lang: Lang,
    pub capture: bool,
    /// Short hotkey hint shown in the footer (backend-specific).
    pub hint: &'a str,
    pub caret: bool,
}

/// Draws the clipboard panel card (geometry from [`crate::panel::Layout`]).
/// Layout remains in logical units, independent of the cat's size.
pub fn draw_panel(pm: &mut Pixmap, v: &PanelView) {
    draw_panel_scaled(pm, v, 1.0);
}

/// Applies backing density before rasterizing vectors, images and glyphs.
pub fn draw_panel_scaled(pm: &mut Pixmap, v: &PanelView, density: f32) {
    let mut cv = Cv {
        pm,
        ts: Transform::from_scale(density, density),
    };
    let lang = v.lang;
    let lt = v.panel.active_layout();

    let card = round_rect(lt.card_x, lt.card_y, lt.card_w, lt.card_h, 12.0);
    // Reading surfaces stay opaque over busy desktops; the cat remains transparent.
    cv.fill(&card, (250, 248, 244, 255));
    cv.stroke(&card, OUTLINE, 2.5);

    if v.panel.ai_view.is_none() {
        for (key, x, y, w) in v.panel.queue_buttons() {
            let label = i18n::queue_button(lang, key, v.panel.queue_open);
            let label = if key == pl::NavKey::QueueView && !v.panel.queue_open {
                format!("{} ({})", label, v.panel.queue.entries().len())
            } else {
                label.to_owned()
            };
            cv.fill(
                &round_rect(
                    x + 1.0,
                    y,
                    w - 2.0,
                    if v.panel.queue_open { 20.0 } else { 15.0 },
                    3.0,
                ),
                (229, 239, 251, 255),
            );
            let size = if v.panel.queue_open { 1.6 } else { 1.4 };
            cv.ui_text(
                &sysfont::truncate_to_width(&label, size, w - 6.0),
                x + 3.0,
                y + 2.0,
                size,
                TEXT,
            );
        }
        if v.panel.queue_open {
            let entries = v.panel.queue.entries();
            let title = i18n::queue_progress(lang, v.panel.queue.pending_count(), entries.len());
            cv.ui_text_bold(&title, lt.row_x, lt.btn_y, 1.8, TEXT);
            let shortcut = crate::hotkey::queue_hotkey(v.panel.queue_hotkey).display();
            let binding = i18n::queue_text(lang, v.panel.queue_shortcut_status());
            let label = if v.panel.queue.next().is_some() {
                format!("{shortcut} · {binding}")
            } else { binding.to_owned() };
            cv.fill(
                &round_rect(lt.search_x, lt.search_y, lt.search_w, lt.search_h, 3.0),
                (229, 239, 251, 255),
            );
            cv.ui_text(
                &sysfont::truncate_to_width(&label, 1.55, lt.search_w - 8.0),
                lt.search_x + 4.0,
                lt.search_y + 2.0,
                1.55,
                TEXT,
            );
            let next = v.panel.queue.next().map(|entry| entry.id);
            for (row, (index, entry)) in entries
                .iter()
                .enumerate()
                .skip(v.panel.queue_start())
                .enumerate()
            {
                let y = lt.rows_y + row as f32 * 22.0;
                if y + 22.0 > lt.footer_y - 46.0 {
                    break;
                }
                if index == v.panel.queue_sel.min(entries.len().saturating_sub(1)) {
                    cv.fill(
                        &round_rect(lt.row_x, y, lt.row_w, 21.0, 3.0),
                        (223, 237, 252, 255),
                    );
                }
                let preview = if entry.image.is_some() {
                    t(lang, Msg::ImageClip)
                } else {
                    entry.flattened()
                };
                let label = format!(
                    "{} {}. {}",
                    if next == Some(entry.id) { "▶" }
                    else if v.panel.queue.is_completed(entry.id) {
                        i18n::queue_text(lang, i18n::QueueText::Pasted)
                    } else { " " },
                    index + 1,
                    preview
                );
                cv.ui_text(
                    &sysfont::truncate_to_width(&label, 1.55, lt.row_w - 8.0),
                    lt.row_x + 4.0,
                    y + 3.0,
                    1.55,
                    if v.panel.queue.is_completed(entry.id) { TEXT_DIM } else { TEXT },
                );
            }
            let rows = ((lt.footer_y - 46.0 - lt.rows_y) / 22.0).max(1.0) as usize;
            if entries.len() > rows {
                let track_h = rows as f32 * 22.0 - 4.0;
                let tx = lt.card_x + lt.card_w - 7.0;
                cv.fill(&round_rect(tx, lt.rows_y + 2.0, 3.5, track_h, 1.7), fade(OUTLINE, 0.12));
                let thumb_h = (track_h * rows as f32 / entries.len() as f32).max(16.0);
                let y = lt.rows_y + 2.0 + (track_h - thumb_h) * v.panel.queue_start() as f32 / (entries.len() - rows) as f32;
                cv.fill(&round_rect(tx, y, 3.5, thumb_h, 1.7), fade(OUTLINE, 0.5));
            }
            if let Some(status) = v.panel.queue_status.or_else(|| v.panel.queue_target_pending.then_some(i18n::QueueText::Target)) {
                let text = if matches!(status, i18n::QueueText::Target) {
                    i18n::queue_target(lang, &shortcut)
                } else {
                    i18n::queue_text(lang, status).to_owned()
                };
                let text = sysfont::truncate_to_width(&text, 1.3, lt.row_w);
                cv.ui_text(&text, lt.row_x, lt.footer_y + 2.0, 1.3, TEXT_DIM);
            }
            return;
        }
    }

    if let Some(view) = &v.panel.ai_view {
        let title = sysfont::truncate_to_width(&view.title, 1.8, lt.btn_view_x - lt.row_x - 8.0);
        cv.ui_text(&title, lt.row_x + 4.0, lt.btn_y + 2.0, 1.8, TEXT);
        cv.fill(
            &round_rect(
                lt.btn_filter_x,
                lt.btn_y,
                crate::panel::BTN,
                crate::panel::BTN,
                4.0,
            ),
            (229, 239, 251, 255),
        );
        cv.ui_text(
            crate::i18n::ai(lang, crate::i18n::AiText::ProjectsIcon),
            lt.btn_filter_x + 4.0,
            lt.btn_y + 2.0,
            1.5,
            TEXT,
        );
        draw_btn(&mut cv, lt.btn_lang_x, lt.btn_y, BtnIcon::Lang(lang));
        draw_btn(&mut cv, lt.btn_close_x, lt.btn_y, BtnIcon::Close);
        cv.fill(
            &round_rect(lt.search_x, lt.search_y, lt.search_w, lt.search_h, 7.0),
            (229, 239, 251, 255),
        );
        let input =
            sysfont::truncate_to_width(&view.input.replace('\n', " | "), 1.4, lt.search_w - 14.0);
        cv.ui_text(&input, lt.search_x + 7.0, lt.search_y + 6.0, 1.4, TEXT_DIM);
        let scroll = view.visible_start(lt.rows);
        for (visible, (i, row)) in view
            .rows
            .iter()
            .enumerate()
            .skip(scroll)
            .take(lt.rows)
            .enumerate()
        {
            let y = lt.rows_y + visible as f32 * lt.row_h;
            if !view.editing && i == view.selected {
                cv.fill(
                    &round_rect(lt.row_x, y, lt.row_w, lt.row_h - 2.0, 5.0),
                    (226, 238, 253, 255),
                );
            }
            let label =
                sysfont::truncate_to_width(row, crate::ai_workbench::BODY_FONT, lt.row_w - 14.0);
            cv.ui_text(
                &label,
                lt.row_x + 7.0,
                y + (lt.row_h - 16.0) / 2.0,
                crate::ai_workbench::BODY_FONT,
                TEXT,
            );
        }
        if view.rows.len() > lt.rows {
            let track_h = lt.row_h * lt.rows as f32 - 4.0;
            let thumb_h = (track_h * lt.rows as f32 / view.rows.len() as f32).max(12.0);
            let thumb_y = lt.rows_y
                + 2.0
                + (track_h - thumb_h)
                    * (scroll as f32 / (view.rows.len() - lt.rows) as f32).min(1.0);
            cv.fill(
                &round_rect(
                    lt.row_x + lt.row_w - 4.0,
                    lt.rows_y + 2.0,
                    3.0,
                    track_h,
                    1.5,
                ),
                fade(OUTLINE, 0.12),
            );
            cv.fill(
                &round_rect(lt.row_x + lt.row_w - 4.0, thumb_y, 3.0, thumb_h, 1.5),
                fade(OUTLINE, 0.5),
            );
        }
        let progress = format!(
            "{}–{} / {}",
            scroll + 1,
            (scroll + lt.rows).min(view.rows.len()),
            view.rows.len()
        );
        let progress_width = sysfont::measure(&progress, 1.1);
        cv.ui_text(
            &progress,
            lt.row_x + lt.row_w - progress_width,
            lt.footer_y + 3.0,
            1.1,
            TEXT_DIM,
        );
        let back = v.panel.workbench_footer_text(lang);
        cv.ui_text(&back, lt.row_x, lt.footer_y + 2.0, 1.35, TEXT_DIM);
        let hint = sysfont::truncate_to_width(&view.hint, 1.15, lt.row_w);
        cv.ui_text(&hint, lt.row_x, lt.footer_y + 17.0, 1.15, TEXT_DIM);
        for i in 0..3 {
            let d = 5.0 + i as f32 * 4.0;
            cv.line(
                &[
                    (lt.card_x + lt.card_w - d, lt.card_y + lt.card_h - 3.0),
                    (lt.card_x + lt.card_w - 3.0, lt.card_y + lt.card_h - d),
                ],
                fade(OUTLINE, 0.45),
                1.6,
            );
        }
        return;
    }
    // header: fish mark + title, vertically centered on the button row
    // (the header strip doubles as the card's move-drag handle)
    let hx = lt.card_x + 10.0;
    let hcy = lt.btn_y + pl::BTN / 2.0;
    {
        let mut pb = PathBuilder::new();
        pb.move_to(hx + 12.0, hcy);
        pb.quad_to(hx + 6.0, hcy - 5.5, hx + 0.5, hcy);
        pb.quad_to(hx + 6.0, hcy + 5.5, hx + 12.0, hcy);
        pb.close();
        let fish = pb.finish();
        cv.fill(&fish, (FISH_BLUE.0, FISH_BLUE.1, FISH_BLUE.2, 255));
        cv.stroke(&fish, OUTLINE, 1.8);
        cv.line(
            &[
                (hx + 12.0, hcy),
                (hx + 16.5, hcy - 4.0),
                (hx + 16.5, hcy + 4.0),
                (hx + 12.0, hcy),
            ],
            OUTLINE,
            1.8,
        );
        cv.fill(&oval(hx + 4.5, hcy - 1.2, 1.0, 1.0), OUTLINE);
    }
    cv.ui_text(t(lang, Msg::PanelTitle), hx + 22.0, hcy - 7.0, 2.0, TEXT);
    if !v.capture {
        // capture paused: small red pause bars next to the title
        let tx = hx + 22.0 + sysfont::measure(t(lang, Msg::PanelTitle), 2.0) + 8.0;
        cv.fill(&round_rect(tx, hcy - 6.5, 3.2, 13.0, 1.3), (217, 79, 79, 255));
        cv.fill(&round_rect(tx + 5.4, hcy - 6.5, 3.2, 13.0, 1.3), (217, 79, 79, 255));
    }

    // header buttons
    draw_btn(&mut cv, lt.btn_view_x, lt.btn_y, BtnIcon::View(v.panel.view == 1));
    draw_btn(&mut cv, lt.btn_filter_x, lt.btn_y, BtnIcon::Filter(v.panel.source.is_some()));
    draw_btn(&mut cv, lt.btn_pause_x, lt.btn_y, BtnIcon::Pause(v.capture));
    draw_btn(&mut cv, lt.btn_clear_x, lt.btn_y, BtnIcon::Trash(v.panel.clear_armed));
    draw_btn(&mut cv, lt.btn_lang_x, lt.btn_y, BtnIcon::Lang(lang));
    draw_btn(&mut cv, lt.btn_close_x, lt.btn_y, BtnIcon::Close);

    // search box
    let (sx, sy, sw, sh) = (lt.search_x, lt.search_y, lt.search_w, lt.search_h);
    let sb = round_rect(sx, sy, sw, sh, 9.0);
    cv.fill(&sb, if v.panel.tag_edit.is_some() { (225,238,253,255) } else { (243, 240, 235, 255) });
    cv.stroke(&sb, fade(OUTLINE, 0.5), 1.6);
    // magnifier
    let scy = sy + sh / 2.0;
    cv.stroke(&oval(sx + 10.0, scy - 1.5, 3.6, 3.6), TEXT_DIM, 1.8);
    cv.line(&[(sx + 13.2, scy + 1.5), (sx + 16.2, scy + 4.5)], TEXT_DIM, 1.8);
    let editor_layout=editor_text_layout(v.panel,None);
    let qx = sx + 23.0;
    // active source filter: a chip inside the search box; query starts after
    if let Some(src) = v.panel.source.as_ref().filter(|_| v.panel.tag_edit.is_none()) {
        let dot = source_color(src);
        let label = editor_layout.source_label.as_deref().unwrap_or("");
        let cw = editor_layout.source_width;
        let chip = round_rect(qx - 2.0, sy + 3.0, cw, sh - 6.0, 7.0);
        cv.fill(&chip, (208, 228, 248, 255));
        cv.stroke(&chip, fade(OUTLINE, 0.45), 1.2);
        cv.fill(&oval(qx + 4.5, scy, 2.6, 2.6), (dot.0, dot.1, dot.2, 255));
        cv.ui_text(label, qx + 10.0, sy + 5.0, 1.4, TEXT);
    }
    let qx=editor_layout.text_x;
    let qpx = EDITOR_FONT;
    let qy = editor_layout.text_y;
    let query = v.panel.tag_edit.as_ref().map_or(v.panel.query.as_str(), |(_, draft)| draft.as_str());
    if query.is_empty() {
        cv.ui_text(t(lang, if v.panel.tag_edit.is_some() { Msg::TagEditHint } else { Msg::SearchHint }), qx, qy, qpx, TEXT_DIM);
        if v.caret {
            cv.fill(&round_rect(qx - 3.0, sy + 3.0, 1.6, sh - 6.0, 0.8), fade(TEXT, 0.7));
        }
    } else {
        let q=editor_layout.visible;
        if v.panel.tag_edit.is_some() && v.panel.tag_select_all {
            cv.fill(&round_rect(qx-1.0, sy+2.0, sysfont::measure(q,qpx)+2.0, sh-4.0, 2.0), (176,207,246,255));
        }
        cv.ui_text(q, qx, qy, qpx, TEXT);
        if v.caret {
            let cx = qx + sysfont::measure(q, qpx) + 2.0;
            cv.fill(&round_rect(cx, sy + 3.0, 1.6, sh - 6.0, 0.8), fade(TEXT, 0.7));
        }
    }

    // rows
    let visible = v.panel.visible(v.store);
    let total = visible.len();
    if total == 0 {
        let (title, help) = if v.store.is_empty() && !v.capture {
            (Msg::PausedEmpty, Msg::PausedHelp)
        } else if v.store.is_empty() {
            (Msg::PanelEmpty, Msg::EmptyHelp)
        } else {
            (Msg::PanelNoMatch, Msg::NoMatchHelp)
        };
        let msg = t(lang, title);
        let w = sysfont::measure(msg, 1.8);
        cv.ui_text(
            msg,
            lt.card_x + (lt.card_w - w) / 2.0,
            lt.rows_y + lt.row_h * lt.rows as f32 / 2.0 - 18.0,
            1.8,
            TEXT_DIM,
        );
        let help = sysfont::truncate_to_width(t(lang, help), 1.55, lt.row_w-8.0);
        let width = sysfont::measure(&help, 1.55);
        cv.ui_text(&help, lt.card_x+(lt.card_w-width)/2.0,
            lt.rows_y + lt.row_h*lt.rows as f32/2.0 + 6.0, 1.55, TEXT_DIM);
    }
    let hover = v
        .panel
        .cursor
        .filter(|(x, _)| (lt.row_x..=lt.row_x + lt.row_w).contains(x));
    let hover_row = hover.and_then(|(_, y)| v.panel.row_at(y, total));
    let now = crate::clipboard::now_ts();
    // two list styles share this loop: the compact "list" (one body line, thin
    // separators) and the roomier "thumbnail" cards (a rounded box per clip
    // with the body wrapped onto two lines). Only a few y-offsets and the
    // background differ; the click zones (pin | body | delete) are identical.
    let thumb = v.panel.view == 1;
    const BODY_PX: f32 = 1.75;
    const BODY_BOLD: usize = 10;
    // a row's pin ★ under the cursor: drawn as a tooltip after the loop (on top)
    let mut pin_tip: Option<(f32, f32, bool)> = None;
    let mut tags_tip: Option<(f32, f32)> = None;
    for i in 0..lt.rows {
        let idx = v.panel.scroll + i;
        let Some(clip) = visible.get(idx) else { break };
        let ry = lt.rows_y + i as f32 * lt.row_h;
        let selected = idx == v.panel.sel;
        let hovered = hover_row == Some(idx);
        // a vertical center for the row's left/right gadgets (pin, delete),
        // and the meta line's baseline, pinned to the row bottom
        let (mid, meta_y) = if thumb {
            (ry + 13.0, ry + lt.row_h - 13.0)
        } else {
            (ry + lt.row_h / 2.0, ry + 20.5)
        };

        if thumb {
            // every clip is its own rounded card; selection/hover tints it
            let bg = if selected {
                ROW_SEL
            } else if hovered {
                ROW_HOVER
            } else {
                (248, 250, 252, 255)
            };
            let card = round_rect(lt.row_x, ry + 1.0, lt.row_w, lt.row_h - 4.0, 8.0);
            cv.fill(&card, bg);
            cv.stroke(&card, fade(OUTLINE, 0.18), 1.0);
        } else {
            let bg = if selected {
                Some(ROW_SEL)
            } else if hovered {
                Some(ROW_HOVER)
            } else {
                None
            };
            if let Some(bg) = bg {
                cv.fill(&round_rect(lt.row_x, ry + 1.0, lt.row_w, lt.row_h - 2.0, 7.0), bg);
            }
        }

        let quick = idx < pl::QUICK_KEYS;
        let right = lt.row_x + lt.row_w;
        let expanded = v.panel.expanded == Some(clip.id);
        // cursor x, but only for the row actually under the pointer
        let hx = hover.filter(|_| hovered).map(|(x, _)| x);

        // body (the whole clip flattened to one line so more of its content
        // shows; the first few characters are bolded for scannability). The
        // thumbnail view wraps it onto a second line for even more. The body
        // shrinks to leave room for the right-side gadget cluster.
        let mut tx = lt.row_x + pl::BODY_X;
        if let Some(image) = clip.thumbnail() {
            let available_h = lt.row_h - 8.0;
            let k = (available_h / image.height() as f32).min(52.0 / image.width() as f32).min(1.0);
            let iw = image.width() as f32 * k;
            let ih = image.height() as f32 * k;
            let iy = ry + (lt.row_h - ih) / 2.0;
            cv.fill(&round_rect(tx, iy, iw, ih, 2.0), (255,255,255,255));
            let transform = cv.ts.pre_translate(tx, iy).pre_scale(k,k);
            cv.pm.draw_pixmap(0,0,image.as_ref(), &PixmapPaint { quality: FilterQuality::Bilinear, ..Default::default() }, transform, None);
            tx += iw + 6.0;
        }
        let cluster = if expanded {
            3.0 * pl::ACT_ZONE
        } else {
            pl::OVF_ZONE + pl::PIN_ZONE + if quick { 16.0 } else { 0.0 }
        };
        if let Some(pos) = v.panel.queue.entries().iter().position(|entry| entry.id == clip.id) {
            let order = format!("[{}]", pos+1);
            cv.ui_text_bold(&order,tx,ry+4.5,BODY_PX,TEXT);
            tx += sysfont::measure(&order,BODY_PX)+4.0;
        }
        let tmax = right - cluster - tx - 6.0;
        let image_label = clip.image.as_ref().map(|image| {
            format!(
                "{} {} × {}",
                t(lang, Msg::ImageClip),
                image.width,
                image.height
            )
        });
        let flat = clip.ocr_text.as_deref().map(|s| {
            // Bound per-frame shaping of potentially long OCR output.
            &s[..s.char_indices().nth(160).map_or(s.len(), |(end, _)| end)]
        }).or(image_label.as_deref()).unwrap_or_else(|| clip.flattened());
        #[cfg(all(windows, not(feature = "portable")))]
        let flat = match v.panel.ocr_status {
            Some((id, generation, msg)) if id == clip.id && generation == clip.image_generation && msg != i18n::ImageTextMessage::Ready =>
                i18n::image_text_message(lang, msg),
            _ => flat,
        };
        let (line1, line2) = if thumb {
            sysfont::wrap_two(flat, BODY_PX, tmax)
        } else {
            (sysfont::truncate_to_width(flat, BODY_PX, tmax), String::new())
        };
        let lead: String = line1.chars().take(BODY_BOLD).collect();
        let rest: String = line1.chars().skip(BODY_BOLD).collect();
        cv.ui_text_bold(&lead, tx, ry + 4.5, BODY_PX, TEXT);
        if !rest.is_empty() {
            cv.ui_text(&rest, tx + sysfont::measure(&lead, BODY_PX), ry + 4.5, BODY_PX, TEXT);
        }
        if !line2.is_empty() {
            cv.ui_text(&line2, tx, ry + 19.5, BODY_PX, TEXT);
        }

        // meta line (source dot + app - age - size)
        let mut meta = i18n::time_ago(lang, now.saturating_sub(clip.ts));
        if !clip.tags.is_empty() {
            meta = format!("{} · {meta}", clip.tags.iter().map(|s| format!("#{s}")).collect::<Vec<_>>().join(" "));
        }
        if clip.text.len() > 500 {
            let size = i18n::fmt_clip_size(lang, clip.text.len() as f32 / 1024.0);
            meta = format!("{meta} - {size}");
        }
        let mut mx = tx;
        if let Some(src) = &clip.source {
            let dot = source_color(src);
            cv.fill(&oval(mx + 2.6, meta_y + 4.3, 2.6, 2.6), (dot.0, dot.1, dot.2, 255));
            mx += 9.0;
            meta = format!("{src} - {meta}");
        }
        let meta = sysfont::truncate_to_width(&meta, 1.35, tmax - (mx - tx));
        cv.ui_text(&meta, mx, meta_y, 1.35, TEXT_DIM);

        // right-side gadgets: the revealed action buttons when this row is
        // expanded, else the collapsed [ quick badge ] [ pin ] [ ... ] cluster.
        if expanded {
            let del_cx = right - pl::ACT_ZONE / 2.0;
            let paste_cx = right - pl::ACT_ZONE - pl::ACT_ZONE / 2.0;
            let hot = |cx: f32| hx.is_some_and(|x| (x - cx).abs() <= pl::ACT_ZONE / 2.0);
            let tags_cx = right - 2.5 * pl::ACT_ZONE;
            draw_row_btn(&mut cv, tags_cx, mid, RowBtn::Tags, hot(tags_cx));
            if hot(tags_cx) { tags_tip = Some((tags_cx,mid)); }
            if clip.image.is_none() {
                draw_row_btn(&mut cv, paste_cx, mid, RowBtn::PasteText, hot(paste_cx));
            }
            draw_row_btn(&mut cv, del_cx, mid, RowBtn::Delete, hot(del_cx));
        } else {
            let ovf_cx = right - pl::OVF_ZONE / 2.0;
            let pin_cx = right - pl::OVF_ZONE - pl::PIN_ZONE / 2.0;
            let pin_hot = hx.is_some_and(|x| (x - pin_cx).abs() <= pl::PIN_ZONE / 2.0);
            // pin star (now on the right; brighter outline on hover)
            let star = star_path(pin_cx, mid, 6.5, 0.0);
            if clip.pinned {
                cv.fill(&star, PIN_GOLD);
                cv.stroke(&star, (180, 140, 30, 255), 1.4);
            } else {
                cv.stroke(&star, fade(TEXT_DIM, if pin_hot { 0.95 } else { 0.55 }), 1.4);
            }
            if pin_hot {
                // teach the Ctrl/Cmd+P shortcut where the user is already looking
                pin_tip = Some((pin_cx, mid, clip.pinned));
            }
            // "..." overflow toggle (brighter on hover)
            let ovf_hot = hx.is_some_and(|x| x > right - pl::OVF_ZONE);
            let dotc = fade(TEXT_DIM, if ovf_hot { 1.0 } else { 0.72 });
            for dxo in [-3.2_f32, 0.0, 3.2] {
                cv.fill(&oval(ovf_cx + dxo, mid, 1.15, 1.15), dotc);
            }
            // quick-copy badge: the first ten rows answer to Ctrl+0..9
            if quick {
                let qcx = right - pl::OVF_ZONE - pl::PIN_ZONE - 9.0;
                let chip = round_rect(qcx - 6.5, mid - 6.5, 13.0, 13.0, 4.0);
                cv.fill(&chip, (243, 240, 235, 255));
                cv.stroke(&chip, fade(OUTLINE, 0.35), 1.2);
                let d = char::from(b'0' + idx as u8).to_string();
                let dw = sysfont::measure(&d, 1.3);
                cv.ui_text(&d, qcx - dw / 2.0, mid - 4.0, 1.3, TEXT_DIM);
            }
        }

        // thin separator between compact rows (cards have their own gap/border)
        if !thumb && i + 1 < lt.rows {
            cv.line(
                &[(lt.row_x + 4.0, ry + lt.row_h), (lt.row_x + lt.row_w - 4.0, ry + lt.row_h)],
                fade(OUTLINE, 0.12),
                1.0,
            );
        }
    }

    // scrollbar
    if total > lt.rows {
        let track_h = lt.row_h * lt.rows as f32 - 4.0;
        let tx = lt.card_x + lt.card_w - 7.0;
        cv.fill(&round_rect(tx, lt.rows_y + 2.0, 3.5, track_h, 1.7), fade(OUTLINE, 0.12));
        let th = (track_h * lt.rows as f32 / total as f32).max(16.0);
        let ty = lt.rows_y + 2.0
            + (track_h - th) * v.panel.scroll as f32 / (total - lt.rows) as f32;
        cv.fill(&round_rect(tx, ty, 3.5, th, 1.7), fade(OUTLINE, 0.45));
    }

    // footer: clip count, then a keyboard-shortcut help line
    cv.line(
        &[(lt.row_x, lt.footer_y - 1.0), (lt.row_x + lt.row_w, lt.footer_y - 1.0)],
        fade(OUTLINE, 0.18),
        1.0,
    );
    let count = i18n::clip_count(lang, v.store.len(), v.store.pinned_count());
    cv.ui_text(&count, lt.card_x + 10.0, lt.footer_y + 3.0, 1.4, TEXT_DIM);
    let keys = t(lang, if v.panel.tag_edit.is_some() { Msg::TagEditKeys } else { Msg::FooterKeys });
    #[cfg(all(windows, not(feature = "portable")))]
    let keys = if v.panel.tag_edit.is_none() && visible.get(v.panel.sel).is_some_and(|clip| clip.image.is_some()) {
        i18n::image_text_message(lang, i18n::ImageTextMessage::Actions)
    } else { keys };
    let keys = sysfont::truncate_to_width(keys, 1.25, lt.row_w);
    let kw = sysfont::measure(&keys, 1.25);
    cv.ui_text(
        &keys,
        lt.card_x + (lt.card_w - kw) / 2.0,
        lt.footer_y + 16.0,
        1.25,
        TEXT_DIM,
    );

    // resize grip: three diagonal score lines in the bottom-right corner
    {
        let (gx, gy) = (lt.card_x + lt.card_w, lt.card_y + lt.card_h);
        for i in 0..3 {
            let d = 5.0 + i as f32 * 4.0;
            cv.line(&[(gx - d, gy - 3.0), (gx - 3.0, gy - d)], fade(OUTLINE, 0.45), 1.6);
        }
    }

    // header-icon tooltips: drawn last so they sit on top of everything. Shown
    // while the cursor rests on one of the header buttons.
    if let Some((cx, cy)) = v.panel.cursor {
        let on = |bx: f32| {
            cx >= bx - 2.0
                && cx <= bx + pl::BTN + 2.0
                && (lt.btn_y - 2.0..=lt.btn_y + pl::BTN + 2.0).contains(&cy)
        };
        let tip = if on(lt.btn_view_x) {
            Some((lt.btn_view_x, Msg::TipView))
        } else if on(lt.btn_filter_x) {
            Some((lt.btn_filter_x, Msg::TipFilter))
        } else if on(lt.btn_pause_x) {
            Some((lt.btn_pause_x, if v.capture { Msg::TipPause } else { Msg::TipResume }))
        } else if on(lt.btn_clear_x) {
            Some((lt.btn_clear_x, Msg::TipClear))
        } else if on(lt.btn_lang_x) {
            Some((lt.btn_lang_x, Msg::TipLang))
        } else if on(lt.btn_close_x) {
            Some((lt.btn_close_x, Msg::TipClose))
        } else {
            None
        };
        if let Some((bx, msg)) = tip {
            draw_tooltip(&mut cv, &lt, bx + pl::BTN / 2.0, lt.btn_y + pl::BTN + 5.0, t(lang, msg));
        }
    }

    // pin ★ tooltip: teaches the keyboard shortcut at the point of use. The
    // cursor can be over a header button or a row pin, never both, so this and
    // the header tooltip above are mutually exclusive.
    if let Some((cx,cy)) = tags_tip {
        draw_tooltip(&mut cv, &lt, cx, cy-22.0, t(lang,Msg::TipTags));
    }
    if let Some((cx, cy, pinned)) = pin_tip {
        let msg = if pinned { Msg::TipUnpin } else { Msg::TipPin };
        draw_tooltip(&mut cv, &lt, cx, cy - 22.0, t(lang, msg));
    }
}

/// A small dark tooltip centered on `anchor_x` with its top at `top_y`, clamped
/// inside the card. Used by the header icons and the per-row pin ★.
fn draw_tooltip(cv: &mut Cv, lt: &pl::Layout, anchor_x: f32, top_y: f32, label: &str) {
    let px = 1.4;
    let pad = 6.0;
    let w = sysfont::measure(label, px) + pad * 2.0;
    let h = 15.0;
    // Guard `min <= max`: a tooltip wider than the card interior would make
    // the upper bound fall below the lower one and panic inside `clamp`.
    let lo = lt.card_x + 4.0;
    let hi = (lt.card_x + lt.card_w - 4.0 - w).max(lo);
    let x = (anchor_x - w / 2.0).clamp(lo, hi);
    let y = top_y.clamp(lt.card_y + 4.0, lt.card_y + lt.card_h - h - 4.0);
    let bg = round_rect(x, y, w, h, 5.0);
    cv.fill(&bg, (54, 47, 38, 240));
    cv.ui_text(label, x + pad, y + (h - 7.0 * px) / 2.0, px, (250, 248, 244, 255));
}

/// A revealed per-row action button.
enum RowBtn {
    Tags,
    PasteText,
    Delete,
}

/// The three background styles shared by header buttons ([`draw_btn`]) and
/// revealed row-action buttons ([`draw_row_btn`]), so the panel's icon chips
/// stay visually consistent.
enum ChipState {
    Neutral,
    Warn,
    Active,
}

fn fill_chip(cv: &mut Cv, bg: &Option<Path>, state: ChipState) {
    let (fill, outline) = match state {
        ChipState::Warn => ((250, 224, 224, 255), (217, 79, 79, 255)),
        ChipState::Active => ((208, 228, 248, 255), (91, 141, 217, 255)),
        ChipState::Neutral => ((243, 240, 235, 255), fade(OUTLINE, 0.45)),
    };
    cv.filled(bg, fill, outline, 1.6, Transform::identity());
}

/// Draws an 18px revealed row-action button (paste-as-text / delete), styled
/// like the header [`draw_btn`] buttons so the panel stays visually consistent.
fn draw_row_btn(cv: &mut Cv, cx: f32, cy: f32, kind: RowBtn, hot: bool) {
    let b = pl::BTN;
    let bg = round_rect(cx - b / 2.0, cy - b / 2.0, b, b, 6.0);
    match kind {
        RowBtn::Tags => {
            fill_chip(cv, &bg, if hot { ChipState::Active } else { ChipState::Neutral });
            cv.ui_text("#", cx-4.0, cy-6.0, 1.65, TEXT);
        }
        RowBtn::Delete => {
            fill_chip(cv, &bg, if hot { ChipState::Warn } else { ChipState::Neutral });
            let c = if hot { (217, 79, 79, 255) } else { TEXT };
            cv.line(&[(cx - 3.4, cy - 3.4), (cx + 3.4, cy + 3.4)], c, 1.9);
            cv.line(&[(cx - 3.4, cy + 3.4), (cx + 3.4, cy - 3.4)], c, 1.9);
        }
        RowBtn::PasteText => {
            fill_chip(cv, &bg, if hot { ChipState::Active } else { ChipState::Neutral });
            let c = if hot { (74, 118, 184, 255) } else { TEXT };
            // a clipboard with text lines = "paste as text"
            cv.stroke(&round_rect(cx - 3.6, cy - 4.4, 7.2, 9.4, 1.6), c, 1.4);
            cv.fill(&round_rect(cx - 1.9, cy - 5.8, 3.8, 2.6, 0.8), c);
            cv.line(&[(cx - 2.0, cy - 0.6), (cx + 2.0, cy - 0.6)], c, 1.1);
            cv.line(&[(cx - 2.0, cy + 1.7), (cx + 2.0, cy + 1.7)], c, 1.1);
        }
    }
}

enum BtnIcon {
    Filter(bool), // source filter currently active?
    Pause(bool),  // capture currently on?
    Trash(bool),  // clear armed (next press clears)?
    Lang(Lang),
    View(bool), // thumbnail (card) view currently on?
    Close,
}

fn draw_btn(cv: &mut Cv, bx: f32, by: f32, icon: BtnIcon) {
    let b = pl::BTN;
    let bg = round_rect(bx, by, b, b, 6.0);
    let state = if matches!(icon, BtnIcon::Pause(false) | BtnIcon::Trash(true)) {
        ChipState::Warn
    } else if matches!(icon, BtnIcon::Filter(true) | BtnIcon::View(true)) {
        ChipState::Active
    } else {
        ChipState::Neutral
    };
    fill_chip(cv, &bg, state);
    let (cx, cy) = (bx + b / 2.0, by + b / 2.0);
    match icon {
        BtnIcon::Filter(active) => {
            // funnel
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 5.2, cy - 4.6);
            pb.line_to(cx + 5.2, cy - 4.6);
            pb.line_to(cx + 1.4, cy + 0.8);
            pb.line_to(cx + 1.4, cy + 5.2);
            pb.line_to(cx - 1.4, cy + 3.8);
            pb.line_to(cx - 1.4, cy + 0.8);
            pb.close();
            let funnel = pb.finish();
            if active {
                cv.fill(&funnel, (74, 118, 184, 255));
            } else {
                cv.stroke(&funnel, TEXT, 1.5);
            }
        }
        BtnIcon::Pause(true) => {
            // capture running -> show pause bars
            cv.fill(&round_rect(cx - 4.0, cy - 4.5, 2.9, 9.0, 1.2), TEXT);
            cv.fill(&round_rect(cx + 1.1, cy - 4.5, 2.9, 9.0, 1.2), TEXT);
        }
        BtnIcon::Pause(false) => {
            // paused -> show play triangle
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 3.1, cy - 4.7);
            pb.line_to(cx + 4.5, cy);
            pb.line_to(cx - 3.1, cy + 4.7);
            pb.close();
            cv.fill(&pb.finish(), (217, 79, 79, 255));
        }
        BtnIcon::Trash(armed) => {
            let c = if armed { (217, 79, 79, 255) } else { TEXT };
            cv.line(&[(cx - 5.0, cy - 4.0), (cx + 5.0, cy - 4.0)], c, 1.7);
            cv.line(&[(cx - 1.8, cy - 5.8), (cx + 1.8, cy - 5.8)], c, 1.7);
            let mut pb = PathBuilder::new();
            pb.move_to(cx - 3.8, cy - 4.0);
            pb.line_to(cx - 3.1, cy + 5.5);
            pb.line_to(cx + 3.1, cy + 5.5);
            pb.line_to(cx + 3.8, cy - 4.0);
            cv.stroke(&pb.finish(), c, 1.7);
        }
        BtnIcon::Lang(lang) => {
            let s = lang.short_label();
            let w = sysfont::measure(s, 1.25);
            sysfont::draw(cv.pm, s, cx - w / 2.0, cy - 4.3, 1.25, TEXT, cv.ts);
        }
        BtnIcon::View(active) => {
            // two stacked cards = the list/thumbnail toggle; filled when the
            // roomy card view is on (mirrors the Filter active convention)
            let top = round_rect(cx - 5.0, cy - 4.8, 10.0, 3.6, 1.2);
            let bot = round_rect(cx - 5.0, cy + 1.2, 10.0, 3.6, 1.2);
            if active {
                cv.fill(&top, (74, 118, 184, 255));
                cv.fill(&bot, (74, 118, 184, 255));
            } else {
                cv.stroke(&top, TEXT, 1.5);
                cv.stroke(&bot, TEXT, 1.5);
            }
        }
        BtnIcon::Close => {
            cv.line(&[(cx - 4.0, cy - 4.0), (cx + 4.0, cy + 4.0)], TEXT, 2.0);
            cv.line(&[(cx - 4.0, cy + 4.0), (cx + 4.0, cy - 4.0)], TEXT, 2.0);
        }
    }
}

// ---- tray icon -------------------------------------------------------------

/// Draw the shared cat-shaped clipboard mark for the native tray/window.
pub fn draw_icon(pm: &mut Pixmap) {
    crate::brand_icon::draw(pm, crate::brand_icon::Surface::Windows);
}

/// Compatibility entry point: rasterize at the destination density directly.
pub fn draw_icon_scaled(pm: &mut Pixmap, _k: f32) {
    draw_icon(pm);
}

#[cfg(test)]
mod readability_tests {
    use super::*;

    fn over(fg: (u8, u8, u8, u8), bg: (u8, u8, u8, u8)) -> (u8, u8, u8, u8) {
        let a = fg.3 as f32 / 255.0;
        let c = |f: u8, b: u8| (f as f32 * a + b as f32 * (1.0 - a)).round() as u8;
        (c(fg.0, bg.0), c(fg.1, bg.1), c(fg.2, bg.2), 255)
    }
    fn luminance(c: (u8, u8, u8, u8)) -> f64 {
        let linear = |v: u8| { let s = v as f64 / 255.0; if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) } };
        0.2126 * linear(c.0) + 0.7152 * linear(c.1) + 0.0722 * linear(c.2)
    }
    #[test]
    fn secondary_panel_text_meets_normal_text_contrast_on_actual_backgrounds() {
        let white = (255, 255, 255, 255);
        for background in [white, over(ROW_SEL, white), (243, 240, 235, 255), (226, 238, 253, 255), (229, 239, 251, 255)] {
            let fg = over(TEXT_DIM, background);
            let ratio = (luminance(background) + 0.05) / (luminance(fg) + 0.05);
            assert!(ratio >= 4.5, "secondary text contrast {ratio:.2} on {background:?}");
        }
    }
    #[test]
    fn rendered_placeholder_and_footer_keep_readable_text_opacity() {
        let mut panel = crate::panel::Panel::default();
        panel.toggle();
        panel.standalone = true;
        let l = panel.active_layout();
        let store = crate::clipboard::ClipStore::default();
        let mut pm = Pixmap::new(l.canvas_w as u32, l.canvas_h as u32).unwrap();
        draw_panel(&mut pm, &PanelView { panel: &panel, store: &store,
            lang: Lang::En, capture: true, hint: "CMD+SHIFT+V", caret: false });
        let count = i18n::clip_count(Lang::En, 0, 0);
        for (name, x, y, w, h, background) in [
            ("placeholder", l.search_x + 24.0, l.search_y + 5.0, 180.0, l.search_h - 9.0, (243, 240, 235, 255)),
            ("clip count", l.card_x + 10.0, l.footer_y + 3.0, sysfont::measure(&count, 1.4), 12.0, (255, 255, 255, 255)),
            ("keyboard hint", l.row_x + 5.0, l.footer_y + 16.0, l.row_w - 30.0, 11.0, (255, 255, 255, 255)),
        ] {
            let mut strongest: f64 = 0.0;
            for py in y as u32..(y + h) as u32 {
                for px in x as u32..(x + w) as u32 {
                    let c = pm.pixel(px, py).unwrap();
                    // tiny-skia stores premultiplied color; composite on white desktop.
                    let a = 255 - c.alpha();
                    let color = (c.red().saturating_add(a), c.green().saturating_add(a), c.blue().saturating_add(a), 255);
                    strongest = strongest.max((luminance(background) + 0.05) / (luminance(color) + 0.05));
                }
            }
            assert!(strongest >= 4.5, "{name} rendered text has only {strongest:.2} contrast");
        }
    }

}
