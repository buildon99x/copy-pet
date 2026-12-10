//! Bounded, on-demand app capture settings. OS discovery belongs to the backend;
//! this modal owns only source identities, display names and local UI state.

use crate::{
    i18n::{self, AppManagerText, Lang},
    panel::NavKey,
    sysfont,
};
use serde::{Deserialize, Serialize};
use tiny_skia::{Paint, Pixmap, Rect, Transform};

pub const WIDTH: f32 = 420.0;
pub const HEIGHT: f32 = 400.0;
pub const ROWS: usize = 6;
pub const MAX_CATALOG: usize = 256;
pub const MAX_ROWS: usize = 512;
pub const MAX_METADATA: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CaptureApp {
    pub source: String,
    pub name: String,
}
impl CaptureApp {
    pub fn sanitized(self) -> Option<Self> {
        if self.source.is_empty() || self.source.len() > 1024 {
            return None;
        }
        let mut name = String::new();
        for c in self.name.trim().chars().filter(|c| !c.is_control()) {
            if name.len() + c.len_utf8() > 1024 {
                break;
            }
            name.push(c);
        }
        let name = if name.is_empty() {
            self.source.clone()
        } else {
            name
        };
        Some(Self {
            source: self.source,
            name,
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    Manage,
    Picker,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Status {
    Ready,
    Loading,
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AppRow {
    pub app: CaptureApp,
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undo {
    pub source: String,
    pub previous_enabled: bool,
    pub expected_enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Close,
    Add,
    Refresh,
    Back,
    Undo,
    SetCapture { source: String, enabled: bool },
    Choose(String),
    ScrollTo(usize),
}
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}
impl Bounds {
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}
pub struct Layout {
    pub close: Bounds,
    pub add: Bounds,
    pub refresh: Bounds,
    pub back: Bounds,
    pub search: Bounds,
    pub list: Bounds,
    pub rows: Vec<Bounds>,
    pub undo: Bounds,
}
pub struct AppManager {
    pub instance: u64,
    pub revision: u64,
    pub mode: Mode,
    pub query: String,
    pub query_select_all: bool,
    pub scroll: usize,
    pub sel: usize,
    pub status: Status,
    pub undo: Option<Undo>,
    pub notice: Option<AppManagerText>,
    rows: Vec<AppRow>,
    pub previous_geometry: (f32, f32, f32, f32),
    pub previous_open: bool,
}
impl AppManager {
    pub fn new(instance: u64, rows: Vec<AppRow>) -> Self {
        let mut manager = Self {
            instance,
            revision: 0,
            mode: Mode::Manage,
            query: String::new(),
            query_select_all: false,
            scroll: 0,
            sel: 0,
            status: Status::Ready,
            undo: None,
            notice: None,
            rows: Vec::new(),
            previous_geometry: (0.0, 0.0, 0.0, 0.0),
            previous_open: false,
        };
        manager.replace_rows(rows);
        manager
    }
    pub fn changed(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }
    pub fn rows(&self) -> &[AppRow] {
        &self.rows
    }
    pub fn filtered_rows(&self) -> Vec<&AppRow> {
        let query = self.query.to_lowercase();
        self.rows
            .iter()
            .filter(|row| {
                query.is_empty()
                    || row.app.name.to_lowercase().contains(&query)
                    || row.app.source.to_lowercase().contains(&query)
            })
            .collect()
    }
    pub fn visible_rows(&self) -> Vec<(usize, &AppRow)> {
        self.filtered_rows()
            .into_iter()
            .enumerate()
            .skip(self.scroll)
            .take(ROWS)
            .collect()
    }
    pub fn row(&self, index: usize) -> Option<&AppRow> {
        self.filtered_rows().get(index).copied()
    }
    pub fn selected(&self) -> Option<&AppRow> {
        self.row(self.sel)
    }
    pub fn replace_rows(&mut self, rows: Vec<AppRow>) {
        self.rows.clear();
        let limit = if self.mode == Mode::Picker {
            MAX_CATALOG
        } else {
            MAX_ROWS
        };
        for row in rows {
            if self.rows.len() >= limit {
                break;
            }
            if !self
                .rows
                .iter()
                .any(|old| crate::clipboard::eq_ci(&old.app.source, &row.app.source))
            {
                self.rows.push(row);
            }
        }
        self.clamp();
        self.changed();
    }
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.query.clear();
        self.query_select_all = false;
        self.scroll = 0;
        self.sel = 0;
        self.notice = None;
        self.changed();
    }
    pub fn set_query(&mut self, query: String) {
        self.query = query
            .chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect();
        self.query_select_all = false;
        self.scroll = 0;
        self.sel = 0;
        self.clamp();
        self.changed();
    }
    pub fn input(&mut self, c: char) {
        if c.is_control() {
            return;
        }
        if self.query_select_all {
            self.query.clear();
            self.query_select_all = false;
        }
        if self.query.chars().count() < 256 {
            self.query.push(c);
            self.scroll = 0;
            self.sel = 0;
            self.clamp();
            self.changed();
        }
    }
    pub fn paste(&mut self, value: &str) {
        let mut query = if self.query_select_all {
            String::new()
        } else {
            self.query.clone()
        };
        let room = 256usize.saturating_sub(query.chars().count());
        query.extend(value.chars().filter(|c| !c.is_control()).take(room));
        self.set_query(query);
    }
    pub fn select_source(&mut self, source: &str) -> bool {
        if let Some(index) = self
            .filtered_rows()
            .iter()
            .position(|r| crate::clipboard::eq_ci(&r.app.source, source))
        {
            self.sel = index;
            self.ensure_visible();
            self.changed();
            true
        } else {
            false
        }
    }
    pub fn scroll_to(&mut self, position: usize) {
        let count = self.filtered_rows().len();
        self.scroll = position.min(count.saturating_sub(ROWS));
        self.sel = self
            .sel
            .clamp(self.scroll, self.scroll + ROWS - 1)
            .min(count.saturating_sub(1));
        self.changed();
    }
    pub fn wheel(&mut self, amount: isize) {
        self.scroll_to(self.scroll.saturating_add_signed(amount));
    }
    fn clamp(&mut self) {
        let len = self.filtered_rows().len();
        self.sel = self.sel.min(len.saturating_sub(1));
        self.scroll = self.scroll.min(len.saturating_sub(ROWS));
    }
    fn ensure_visible(&mut self) {
        self.clamp();
        if self.sel < self.scroll {
            self.scroll = self.sel;
        } else if self.sel >= self.scroll + ROWS {
            self.scroll = self.sel + 1 - ROWS;
        }
    }
    pub fn nav(&mut self, key: NavKey) -> Action {
        match key {
            NavKey::Esc => {
                return if self.mode == Mode::Picker {
                    Action::Back
                } else {
                    Action::Close
                }
            }
            NavKey::SelectAll => {
                self.query_select_all = true;
                self.changed();
            }
            NavKey::Backspace => {
                if self.query_select_all {
                    self.query.clear();
                    self.query_select_all = false;
                } else {
                    self.query.pop();
                }
                self.scroll = 0;
                self.sel = 0;
                self.clamp();
                self.changed();
            }
            NavKey::Enter => {
                if let Some(row) = self.selected() {
                    return if self.mode == Mode::Picker {
                        Action::Choose(row.app.source.clone())
                    } else {
                        Action::SetCapture {
                            source: row.app.source.clone(),
                            enabled: !row.enabled,
                        }
                    };
                }
            }
            NavKey::Left | NavKey::Right if self.mode == Mode::Manage => {
                if let Some(row) = self.selected() {
                    return Action::SetCapture {
                        source: row.app.source.clone(),
                        enabled: key == NavKey::Right,
                    };
                }
            }
            NavKey::Up => self.sel = self.sel.saturating_sub(1),
            NavKey::Down => self.sel = self.sel.saturating_add(1),
            NavKey::PageUp => self.sel = self.sel.saturating_sub(ROWS),
            NavKey::PageDown => self.sel = self.sel.saturating_add(ROWS),
            NavKey::Home => self.sel = 0,
            NavKey::End => self.sel = self.filtered_rows().len().saturating_sub(1),
            _ => {}
        }
        self.ensure_visible();
        self.changed();
        Action::None
    }
    pub fn layout(&self) -> Layout {
        Layout {
            close: Bounds {
                x: 350.0,
                y: 12.0,
                w: 54.0,
                h: 26.0,
            },
            add: Bounds {
                x: 16.0,
                y: 72.0,
                w: 100.0,
                h: 28.0,
            },
            refresh: Bounds {
                x: 126.0,
                y: 72.0,
                w: 100.0,
                h: 28.0,
            },
            back: Bounds {
                x: 236.0,
                y: 72.0,
                w: 100.0,
                h: 28.0,
            },
            search: Bounds {
                x: 16.0,
                y: 108.0,
                w: 388.0,
                h: 28.0,
            },
            list: Bounds {
                x: 16.0,
                y: 146.0,
                w: 388.0,
                h: 192.0,
            },
            rows: (0..ROWS)
                .map(|n| Bounds {
                    x: 16.0,
                    y: 146.0 + n as f32 * 32.0,
                    w: 388.0,
                    h: 32.0,
                })
                .collect(),
            undo: Bounds {
                x: 318.0,
                y: 354.0,
                w: 86.0,
                h: 30.0,
            },
        }
    }
    pub fn click(&mut self, x: f32, y: f32) -> Action {
        let l = self.layout();
        if l.close.contains(x, y) {
            return Action::Close;
        }
        if l.add.contains(x, y) && self.mode == Mode::Manage {
            return Action::Add;
        }
        if l.refresh.contains(x, y) && self.mode == Mode::Picker {
            return Action::Refresh;
        }
        if l.back.contains(x, y) && self.mode == Mode::Picker {
            return Action::Back;
        }
        if l.undo.contains(x, y) && self.mode == Mode::Manage && self.undo.is_some() {
            return Action::Undo;
        }
        if l.search.contains(x, y) {
            self.query_select_all = false;
            self.changed();
            return Action::None;
        }
        let count = self.filtered_rows().len();
        if count > ROWS && x >= 400.0 && l.list.contains(x, y) {
            let position = (((y - l.list.y) / l.list.h).clamp(0.0, 1.0)
                * count.saturating_sub(ROWS) as f32)
                .round() as usize;
            self.scroll_to(position);
            return Action::None;
        }
        for (offset, bounds) in l.rows.iter().enumerate() {
            if bounds.contains(x, y) {
                let index = self.scroll + offset;
                if let Some(row) = self.row(index) {
                    let action = if x >= 300.0 {
                        if self.mode == Mode::Picker {
                            if self.status == Status::Ready {
                                Action::Choose(row.app.source.clone())
                            } else {
                                Action::None
                            }
                        } else {
                            Action::SetCapture {
                                source: row.app.source.clone(),
                                enabled: !row.enabled,
                            }
                        }
                    } else {
                        Action::None
                    };
                    self.sel = index;
                    self.changed();
                    return action;
                }
            }
        }
        Action::None
    }
    pub fn status_text(&self, lang: Lang) -> &'static str {
        let key = self.notice.or_else(|| match self.status {
            Status::Loading => Some(AppManagerText::Loading),
            Status::Failed => Some(AppManagerText::Failed),
            Status::Ready if self.filtered_rows().is_empty() => {
                Some(if self.mode == Mode::Picker {
                    AppManagerText::PickerEmpty
                } else {
                    AppManagerText::Empty
                })
            }
            _ => None,
        });
        key.map_or("", |key| i18n::app_manager(lang, key))
    }
    pub fn draw_scaled(&self, pm: &mut Pixmap, origin: (f32, f32), lang: Lang, density: f32) {
        let ts = Transform::from_translate(origin.0, origin.1).post_scale(density, density);
        let rect = |pm: &mut Pixmap, b: Bounds, color: (u8, u8, u8, u8)| {
            let mut p = Paint::default();
            p.set_color_rgba8(color.0, color.1, color.2, color.3);
            if let Some(r) = Rect::from_xywh(b.x, b.y, b.w, b.h) {
                pm.fill_rect(r, &p, ts, None);
            }
        };
        let text = |pm: &mut Pixmap, s: &str, x: f32, y: f32, size: f32| {
            sysfont::draw(pm, s, x, y, size, (67, 62, 57, 255), ts)
        };
        rect(
            pm,
            Bounds {
                x: 0.0,
                y: 0.0,
                w: WIDTH,
                h: HEIGHT,
            },
            (250, 248, 244, 255),
        );
        text(
            pm,
            i18n::app_manager(lang, AppManagerText::Title),
            16.0,
            16.0,
            2.1,
        );
        text(
            pm,
            i18n::app_manager(
                lang,
                if self.mode == Mode::Picker {
                    AppManagerText::PickerHint
                } else {
                    AppManagerText::Hint
                },
            ),
            16.0,
            46.0,
            1.45,
        );
        let l = self.layout();
        let mut button = |bounds: Bounds, key: AppManagerText| {
            rect(pm, bounds, (232, 228, 220, 255));
            text(
                pm,
                i18n::app_manager(lang, key),
                bounds.x + 8.0,
                bounds.y + 7.0,
                1.6,
            );
        };
        button(l.close, AppManagerText::Close);
        if self.mode == Mode::Manage {
            button(l.add, AppManagerText::Add);
        } else {
            button(l.refresh, AppManagerText::Refresh);
            button(l.back, AppManagerText::Back);
        }
        if self.mode == Mode::Manage && self.undo.is_some() {
            button(l.undo, AppManagerText::Undo);
        }
        rect(pm, l.search, (255, 255, 255, 255));
        let viewport = crate::panel::Rect {
            x: 24.0,
            y: 112.0,
            w: 372.0,
            h: 21.0,
        };
        let edit = crate::render::single_line_text_layout(&self.query, viewport, 24.0, 115.0, None);
        if self.query_select_all && !self.query.is_empty() {
            rect(
                pm,
                Bounds {
                    x: edit.text_x,
                    y: edit.viewport.y,
                    w: (edit.x_at(edit.end) - edit.text_x).max(1.0),
                    h: edit.viewport.h,
                },
                (181, 213, 236, 255),
            );
        }
        if self.query.is_empty() {
            text(
                pm,
                i18n::app_manager(lang, AppManagerText::Search),
                24.0,
                115.0,
                1.8,
            );
        } else {
            text(pm, edit.visible, edit.text_x, edit.text_y, 1.8);
        }
        let count = self.filtered_rows().len();
        for (offset, (index, row)) in self.visible_rows().into_iter().enumerate() {
            let b = l.rows[offset];
            rect(
                pm,
                b,
                if index == self.sel {
                    (220, 234, 242, 255)
                } else {
                    (242, 239, 233, 255)
                },
            );
            let name = sysfont::truncate_to_width(&row.app.name, 1.6, 204.0);
            text(pm, &name, b.x + 7.0, b.y + 2.0, 1.6);
            let source = sysfont::truncate_to_width(&row.app.source, 1.1, 204.0);
            text(pm, &source, b.x + 7.0, b.y + 18.0, 1.1);
            if self.mode == Mode::Manage {
                text(
                    pm,
                    i18n::source_capture_action(lang, row.enabled),
                    230.0,
                    b.y + 10.0,
                    1.1,
                );
            }
            let key = if self.mode == Mode::Picker {
                AppManagerText::Add
            } else if row.enabled {
                AppManagerText::DontCollect
            } else {
                AppManagerText::Collect
            };
            // Distinguish the current-state caption from the clickable action.
            // Keep the scrollbar strip outside the button's painted bounds.
            rect(pm, Bounds { x: 300.0, y: b.y + 4.0,
                w: if count > ROWS { 100.0 } else { 104.0 }, h: 24.0 },
                if self.mode == Mode::Picker && self.status != Status::Ready {
                    (229, 226, 219, 255)
                } else { (248, 247, 243, 255) });
            text(pm, i18n::app_manager(lang, key), 307.0, b.y + 9.0, 1.45);
        }
        if count > ROWS {
            let thumb = (ROWS as f32 / count as f32 * 192.0).max(14.0);
            let y = 146.0 + self.scroll as f32 / (count - ROWS) as f32 * (192.0 - thumb);
            rect(
                pm,
                Bounds {
                    x: 400.0,
                    y: 146.0,
                    w: 4.0,
                    h: 192.0,
                },
                (226, 223, 217, 255),
            );
            rect(
                pm,
                Bounds {
                    x: 400.0,
                    y,
                    w: 4.0,
                    h: thumb,
                },
                (128, 122, 113, 255),
            );
        }
        let status = self.status_text(lang);
        if !status.is_empty() {
            let label = sysfont::truncate_to_width(status, 1.4, 290.0);
            text(pm, &label, 16.0, 366.0, 1.4);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(source: &str, name: &str, enabled: bool) -> AppRow {
        AppRow {
            app: CaptureApp {
                source: source.into(),
                name: name.into(),
            },
            enabled,
        }
    }

    #[test]
    fn unicode_search_and_keyboard_selection_never_touch_hidden_rows() {
        let mut manager = AppManager::new(
            7,
            vec![
                row("editor", "메모장", true),
                row("browser", "Browser", false),
            ],
        );
        manager.set_query("메모".into());
        assert_eq!(manager.visible_rows().len(), 1);
        assert_eq!(manager.selected().unwrap().app.source, "editor");
        assert_eq!(
            manager.nav(crate::panel::NavKey::Enter),
            Action::SetCapture {
                source: "editor".into(),
                enabled: false
            }
        );
        manager.set_query("없는 앱".into());
        assert_eq!(manager.nav(crate::panel::NavKey::Enter), Action::None);
        assert_eq!(manager.click(400.0, 160.0), Action::None);
    }

    #[test]
    fn catalog_is_bounded_case_insensitive_and_picker_enter_is_explicit_add() {
        let mut manager = AppManager::new(9, Vec::new());
        manager.set_mode(Mode::Picker);
        let mut apps = vec![
            row("Editor", "Editor", true),
            row("editor", "Duplicate", true),
        ];
        apps.extend((0..400).map(|n| row(&format!("app{n}"), &format!("App {n}"), true)));
        manager.replace_rows(apps);
        assert_eq!(manager.rows().len(), MAX_CATALOG);
        assert_eq!(
            manager.nav(crate::panel::NavKey::Enter),
            Action::Choose("Editor".into())
        );
        assert!(manager.layout().rows.len() <= ROWS);
    }
    #[test]
    fn selected_unicode_paste_is_one_bounded_edit() {
        let mut manager = AppManager::new(11, Vec::new());
        manager.set_query("old".into());
        manager.query_select_all = true;
        let before = manager.revision;
        manager.paste(&format!("{}\n", "한글".repeat(200)));
        assert_eq!(manager.query.chars().count(), 256);
        assert!(manager.query.starts_with("한글"));
        assert_eq!(manager.revision, before + 1);
        assert!(!manager.query_select_all);
    }
    #[test]
    fn scrollbar_click_never_toggles_or_adds_a_row() {
        let rows = (0..20)
            .map(|n| row(&format!("app{n}"), &format!("App {n}"), true))
            .collect();
        let mut manager = AppManager::new(12, rows);
        assert_eq!(manager.click(402.0, 320.0), Action::None);
        assert!(manager.scroll > 0);
        manager.set_mode(Mode::Picker);
        assert_eq!(manager.click(402.0, 320.0), Action::None);
    }
}
