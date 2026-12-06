//! Quiet, window-local semantics for the painted UI. Platform adapters publish
//! this tree and route commands through Pet; no external application is queried.

use crate::{
    cat::CatKind,
    clipboard::Clip,
    i18n::{self, AccessibilityText as A, Msg, PickerText},
    panel::{self, NavKey},
    pet::Pet,
};
use accesskit::{
    Action, ActionData, ActionRequest, Node, NodeId, Rect, Role, TextPosition, TextSelection,
    TreeId, TreeInfo, TreeUpdate,
};
use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

pub const ROOT: NodeId = NodeId(1);

/// Bound both queue count and retained bytes at the foreign-thread boundary.
/// Collect into a new String so a short slice cannot retain a huge allocation.
pub fn bound_action_request(mut request: ActionRequest) -> Option<ActionRequest> {
    if request.target_tree != TreeId::ROOT {
        return None;
    }
    match (&request.action, &mut request.data) {
        (Action::SetValue | Action::ReplaceSelectedText, Some(ActionData::Value(value))) => {
            *value = value.chars().take(256).collect();
        }
        (Action::SetTextSelection, Some(ActionData::SetTextSelection(_)))
        | (Action::SetValue, Some(ActionData::NumericValue(_)))
        | (Action::Increment | Action::Decrement, None)
        | (Action::ScrollDown | Action::ScrollUp, Some(ActionData::ScrollUnit(_)))
        | (Action::ScrollDown | Action::ScrollUp, None)
        | (Action::Click | Action::Focus, None) => {}
        _ => return None,
    }
    if matches!(request.data,Some(ActionData::NumericValue(value)) if !value.is_finite()) {
        return None;
    }
    Some(request)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Companion,
    Flyout,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Focus,
    PetCat,
    OpenGallery,
    OpenHistory,
    SelectCat(CatKind),
    Preview(u8),
    ApplyCat,
    Close,
    CycleSource,
    ToggleView,
    ToggleCapture,
    ClearHistory,
    ToggleLanguage,
    Navigation(NavKey),
    ScrollTo { queue: bool, position: usize },
    SelectClip(u64),
    SelectQueue(u64),
    Copy(u64),
    PasteText(u64),
    TogglePin(u64),
    More(u64),
    EditTags(u64),
    Delete(u64),
    ToggleQueue(u64),
    BeginSearch,
    BeginTags(u64),
    SetSearch(String),
    SetTagsDraft { id: u64, value: String },
}

#[derive(Clone)]
struct Editor {
    id: Option<u64>,
    value: String,
    run: NodeId,
    /// The exact range advertised for this editor and current draft, including
    /// a legacy tag select-all that predates assistive focus.
    selection: (usize, usize),
}

/// A field-local image clips text and selection without allocating a mask for
/// the whole pet window. Exactly one backing-density image is retained.
struct EditorRaster {
    density: u32,
    x: i32,
    y: i32,
    image: tiny_skia::Pixmap,
}
struct EditorOverlay {
    viewport: panel::Rect,
    text: String,
    text_x: f32,
    text_y: f32,
    placeholder: bool,
    tags: bool,
    selected: Option<panel::Rect>,
    caret: panel::Rect,
    raster: Option<EditorRaster>,
}
impl EditorOverlay {
    fn new(pet: &Pet, editor: &Editor, anchor: usize, focus: usize) -> Option<Self> {
        let mut layout = crate::render::editor_text_layout(&pet.panel, Some(focus));
        if anchor != focus && (anchor < layout.start || anchor > layout.end) {
            let alternative = crate::render::editor_text_layout(&pet.panel, Some(anchor));
            if focus >= alternative.start && focus <= alternative.end {
                layout = alternative;
            }
        }
        let viewport = layout.viewport;
        if viewport.w < 2.0 || viewport.h < 2.0 {
            return None;
        }
        let left = layout.x_at(anchor.min(focus));
        let right = layout.x_at(anchor.max(focus));
        let start = (left - 0.5).max(viewport.x);
        let end = (right + 0.5).min(viewport.x + viewport.w);
        let selected = (anchor != focus && end > start).then_some(panel::Rect {
            x: start,
            y: viewport.y,
            w: end - start,
            h: viewport.h,
        });
        let placeholder = editor.value.is_empty();
        let text = if placeholder {
            crate::sysfont::truncate_to_width(
                i18n::t(
                    pet.lang(),
                    if editor.id.is_some() {
                        Msg::TagEditHint
                    } else {
                        Msg::SearchHint
                    },
                ),
                crate::render::EDITOR_FONT,
                (viewport.w - 6.0).max(0.0),
            )
        } else {
            layout.visible.to_owned()
        };
        let caret_x = if placeholder {
            layout.text_x - 3.0
        } else {
            layout.x_at(focus) + 2.0
        };
        let caret = panel::Rect {
            x: caret_x.clamp(viewport.x, viewport.x + viewport.w - 1.6),
            y: viewport.y + 1.0,
            w: 1.6,
            h: viewport.h - 2.0,
        };
        Some(Self {
            viewport,
            text,
            text_x: layout.text_x,
            text_y: layout.text_y,
            placeholder,
            tags: editor.id.is_some(),
            selected,
            caret,
            raster: None,
        })
    }
    fn rasterize(&mut self, density: f32) -> bool {
        let x = (self.viewport.x * density).floor() as i32;
        let y = (self.viewport.y * density).floor() as i32;
        let w = ((self.viewport.x + self.viewport.w) * density).ceil() as i32 - x;
        let h = ((self.viewport.y + self.viewport.h) * density).ceil() as i32 - y;
        // At most four MiB for this single text field, even at unusual scales.
        if w <= 0
            || h <= 0
            || (w as usize)
                .checked_mul(h as usize)
                .is_none_or(|pixels| pixels > 1024 * 1024)
        {
            return false;
        }
        let Some(mut image) = tiny_skia::Pixmap::new(w as u32, h as u32) else {
            return false;
        };
        let (r, g, b) = if self.tags {
            (225, 238, 253)
        } else {
            (243, 240, 235)
        };
        image.fill(tiny_skia::Color::from_rgba8(r, g, b, 255));
        let origin_x = x as f32 / density;
        let origin_y = y as f32 / density;
        let transform = tiny_skia::Transform::from_scale(density, density);
        if let Some(selection) = self.selected {
            if let Some(rect) = tiny_skia::Rect::from_xywh(
                selection.x - origin_x,
                selection.y - origin_y,
                selection.w,
                selection.h,
            ) {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color_rgba8(176, 207, 246, 255);
                image.fill_rect(rect, &paint, transform, None);
            }
        }
        crate::sysfont::draw(
            &mut image,
            &self.text,
            self.text_x - origin_x,
            self.text_y - origin_y,
            crate::render::EDITOR_FONT,
            if self.placeholder {
                (105, 97, 87, 255)
            } else {
                (84, 72, 58, 255)
            },
            transform,
        );
        self.raster = Some(EditorRaster {
            density: density.to_bits(),
            x,
            y,
            image,
        });
        true
    }
}
impl Editor {
    fn command(&self, value: String) -> Command {
        match self.id {
            Some(id) => Command::SetTagsDraft { id, value },
            None => Command::SetSearch(value),
        }
    }
    fn limit(&self) -> usize {
        if self.id.is_some() {
            256
        } else {
            60
        }
    }
}

struct Snapshot {
    nodes: Vec<(NodeId, Node)>,
    invoke: BTreeMap<NodeId, Command>,
    focus: BTreeMap<NodeId, Command>,
    editors: BTreeMap<NodeId, Editor>,
}
impl Snapshot {
    fn new(label: &str, language: &str, bounds: Rect) -> Self {
        let mut root = Node::new(Role::Window);
        root.set_label(label);
        root.set_description(i18n::accessibility(
            i18n::Lang::from_code(language).unwrap_or(i18n::Lang::En),
            A::KeyboardMode,
        ));
        root.set_language(language);
        root.set_bounds(bounds);
        Self {
            nodes: vec![(ROOT, root)],
            invoke: BTreeMap::new(),
            focus: BTreeMap::new(),
            editors: BTreeMap::new(),
        }
    }
    fn add(
        &mut self,
        parent: NodeId,
        id: NodeId,
        mut node: Node,
        invoke: Option<Command>,
        focus: Option<Command>,
    ) {
        if let Some(command) = invoke {
            node.add_action(Action::Click);
            self.invoke.insert(id, command);
        }
        if let Some(command) = focus {
            node.add_action(Action::Focus);
            self.focus.insert(id, command);
        }
        self.nodes
            .iter_mut()
            .find(|(key, _)| *key == parent)
            .unwrap()
            .1
            .push_child(id);
        self.nodes.push((id, node));
    }
    fn button(&mut self, parent: NodeId, id: NodeId, label: &str, bounds: Rect, command: Command) {
        let mut node = Node::new(Role::Button);
        node.set_label(label);
        node.set_bounds(bounds);
        self.add(parent, id, node, Some(command), Some(Command::Focus));
    }
    fn label(&mut self, id: NodeId, label: &str, bounds: Rect) {
        let mut node = Node::new(Role::Label);
        node.set_value(label);
        node.set_label(label);
        node.set_bounds(bounds);
        self.add(ROOT, id, node, None, None);
    }
    fn scrollbar(
        &mut self,
        id: NodeId,
        label: &str,
        bounds: Rect,
        current: usize,
        max: usize,
        page: usize,
    ) {
        // AccessKit consumer 0.39 marks ScrollBar read-only even with SetValue.
        // A vertical position slider exposes the same painted range as writable
        // on Windows; keep the explicit scroll name, bounds and page increments.
        let mut node = Node::new(Role::Slider);
        node.set_label(label);
        node.set_bounds(bounds);
        node.set_orientation(accesskit::Orientation::Vertical);
        node.set_numeric_value(current as f64);
        node.set_min_numeric_value(0.0);
        node.set_max_numeric_value(max as f64);
        node.set_numeric_value_step(1.0);
        node.set_numeric_value_jump(page as f64);
        for action in [Action::SetValue, Action::Increment, Action::Decrement] {
            node.add_action(action);
        }
        self.add(ROOT, id, node, None, Some(Command::Focus));
    }
}

/// One model per native window. Clip identity, rather than row position, owns
/// its node IDs. Allocated IDs are never recycled during the window lifetime.
pub struct Model {
    ids: BTreeMap<(bool, u64, u8), NodeId>,
    next_id: u64,
    focus: NodeId,
    active: bool,
    /// Ordinary Ctrl+A editing is independent from semantic Tab navigation.
    editing: bool,
    selection: Option<(NodeId, String, usize, usize)>,
    revisions: Option<(u64, u64)>,
    fingerprint: Option<u64>,
    focus_fingerprint: Option<u64>,
    /// One rectangle only; independent from the published-tree fingerprint.
    focus_bounds: Option<(u64, Option<Rect>)>,
    editor_overlay: Option<(u64, Option<EditorOverlay>)>,
    context: Option<u8>,
    #[cfg(test)]
    snapshot_builds: usize,
    #[cfg(test)]
    overlay_rasters: usize,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            ids: BTreeMap::new(),
            next_id: 1000,
            focus: ROOT,
            active: false,
            editing: false,
            selection: None,
            revisions: None,
            fingerprint: None,
            focus_fingerprint: None,
            focus_bounds: None,
            editor_overlay: None,
            context: None,
            #[cfg(test)]
            snapshot_builds: 0,
            #[cfg(test)]
            overlay_rasters: 0,
        }
    }
}

fn bounds(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect::new(x as f64, y as f64, (x + w) as f64, (y + h) as f64)
}

/// Limits announcements without copying or flattening an entire large clip.
fn summary(text: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    let mut count = 0;
    for (index, c) in text.chars().take(2049).enumerate() {
        if index == 2048 {
            out.push('…');
            break;
        }
        if c.is_whitespace() || c.is_control() {
            space = !out.is_empty();
            continue;
        }
        if space && count < 240 {
            out.push(' ');
            count += 1;
        }
        space = false;
        if count == 240 {
            out.push('…');
            break;
        }
        out.push(c);
        count += 1;
    }
    out
}
fn clip_label(pet: &Pet, clip: &Clip) -> String {
    if let Some(image) = &clip.image {
        format!(
            "{} {} × {}",
            i18n::t(pet.lang(), Msg::ImageClip),
            image.width,
            image.height
        )
    } else {
        summary(&clip.text)
    }
}

impl Model {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn has_focus(&self) -> bool {
        self.active
    }
    /// Paint ordinary or assistive editor feedback before the semantic focus
    /// ring. Animation-only frames reuse one field-local raster; the caret is
    /// a cheap primitive and never invalidates that raster.
    pub fn draw_editor_selection(
        &mut self,
        pet: &Pet,
        surface: Surface,
        pm: &mut tiny_skia::Pixmap,
        density: f32,
    ) {
        self.sync_focus(pet, surface);
        if !self.active && !self.editing {
            self.editor_overlay = None;
            return;
        }
        if !density.is_finite() || density <= 0.0 {
            return;
        }
        let key = self.semantic_fingerprint(pet, surface);
        if self
            .editor_overlay
            .as_ref()
            .is_none_or(|(cached, _)| *cached != key)
        {
            let snapshot = self.snapshot(pet, surface);
            self.cache_editor_overlay(key, pet, &snapshot);
        }
        let Some((_, Some(overlay))) = self.editor_overlay.as_mut() else {
            return;
        };
        let rebuild = overlay
            .raster
            .as_ref()
            .is_none_or(|raster| raster.density != density.to_bits());
        if rebuild && !overlay.rasterize(density) {
            return;
        }
        #[cfg(test)]
        if rebuild {
            self.overlay_rasters += 1;
        }
        let raster = overlay.raster.as_ref().unwrap();
        pm.draw_pixmap(
            raster.x,
            raster.y,
            raster.image.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
        if let Some(rect) = tiny_skia::Rect::from_xywh(
            overlay.caret.x,
            overlay.caret.y,
            overlay.caret.w,
            overlay.caret.h,
        ) {
            let mut paint = tiny_skia::Paint::default();
            paint.set_color_rgba8(84, 72, 58, 255);
            pm.fill_rect(
                rect,
                &paint,
                tiny_skia::Transform::from_scale(density, density),
                None,
            );
        }
    }
    fn cache_editor_overlay(&mut self, key: u64, pet: &Pet, snapshot: &Snapshot) {
        if self
            .editor_overlay
            .as_ref()
            .is_some_and(|(cached, _)| *cached == key)
        {
            return;
        }
        let overlay = if self.active || self.editing {
            snapshot.editors.get(&self.focus).and_then(|editor| {
                let selection = snapshot
                    .nodes
                    .iter()
                    .find(|(id, _)| *id == self.focus)?
                    .1
                    .text_selection()?;
                EditorOverlay::new(
                    pet,
                    editor,
                    selection.anchor.character_index,
                    selection.focus.character_index,
                )
            })
        } else {
            None
        };
        self.editor_overlay = Some((key, overlay));
    }
    pub fn clear_focus(&mut self) {
        self.active = false;
        self.editing = false;
        self.focus = ROOT;
        self.selection = None;
        self.focus_bounds = None;
        self.editor_overlay = None;
    }
    /// Synchronize an existing semantic keyboard mode with a physical click.
    /// This never activates a control or starts the mode for ordinary mouse use.
    pub fn pointer_focus(&mut self, pet: &Pet, surface: Surface, x: f64, y: f64) {
        if !self.active && !self.editing {
            return;
        }
        self.sync_focus(pet, surface);
        if !self.active && !self.editing {
            return;
        }
        let snapshot = self.snapshot(pet, surface);
        let mut depths = BTreeMap::from([(ROOT, 0usize)]);
        let mut found = None;
        // Snapshot::add always emits parents before children. Later nodes at
        // the same depth win, matching painted controls over their containers.
        for (id, node) in &snapshot.nodes {
            let depth = depths.get(id).copied().unwrap_or(0);
            for child in node.children() {
                depths.insert(*child, depth + 1);
            }
            if !snapshot.focus.contains_key(id) {
                continue;
            }
            let Some(rect) = node.bounds() else {
                continue;
            };
            if x >= rect.x0
                && x < rect.x1
                && y >= rect.y0
                && y < rect.y1
                && found.is_none_or(|(_, previous)| depth >= previous)
            {
                found = Some((*id, depth));
            }
        }
        if let Some((id, _)) = found {
            self.focus = id;
            self.selection = None;
            self.focus_bounds = None;
            if !self.active && !snapshot.editors.contains_key(&id) {
                self.editing = false;
            }
        } else {
            self.clear_focus();
        }
    }
    pub fn focused_bounds(&mut self, pet: &Pet, surface: Surface) -> Option<Rect> {
        self.sync_focus(pet, surface);
        if !self.active {
            return None;
        }
        let key = self.semantic_fingerprint(pet, surface);
        if let Some((cached, bounds)) = self.focus_bounds {
            if cached == key {
                return bounds;
            }
        }
        let snapshot = self.snapshot(pet, surface);
        self.cache_focus_bounds(key, &snapshot);
        self.cache_editor_overlay(key, pet, &snapshot);
        self.focus_bounds.and_then(|(_, bounds)| bounds)
    }
    fn cache_focus_bounds(&mut self, key: u64, snapshot: &Snapshot) {
        let bounds = if self.active {
            snapshot
                .nodes
                .iter()
                .find(|(id, _)| *id == self.focus)
                .and_then(|(_, node)| node.bounds())
        } else {
            None
        };
        self.focus_bounds = Some((key, bounds));
    }
    fn row_id(&mut self, queue: bool, clip: u64, slot: u8) -> NodeId {
        *self.ids.entry((queue, clip, slot)).or_insert_with(|| {
            let id = NodeId(self.next_id);
            self.next_id += 1;
            id
        })
    }
    pub fn update(&mut self, pet: &Pet, surface: Surface) -> TreeUpdate {
        let snapshot = self.snapshot(pet, surface);
        self.reconcile_focus(pet, surface, &snapshot);
        let key = self.semantic_fingerprint(pet, surface);
        self.fingerprint = Some(key);
        self.focus_fingerprint = self.fingerprint;
        self.cache_focus_bounds(key, &snapshot);
        self.cache_editor_overlay(key, pet, &snapshot);
        TreeUpdate {
            nodes: snapshot.nodes,
            tree: Some(TreeInfo::new(ROOT)),
            tree_id: TreeId::ROOT,
            focus: self.focus,
        }
    }
    /// Reconcile keyboard-only focus without consuming a platform tree update.
    /// Animation-only ticks share the cached fingerprint and do no tree work.
    pub fn sync_focus(&mut self, pet: &Pet, surface: Surface) {
        if (!self.active && !self.editing)
            || self.focus_fingerprint == Some(self.semantic_fingerprint(pet, surface))
        {
            return;
        }
        let snapshot = self.snapshot(pet, surface);
        self.reconcile_focus(pet, surface, &snapshot);
        let key = self.semantic_fingerprint(pet, surface);
        self.focus_fingerprint = Some(key);
        self.cache_focus_bounds(key, &snapshot);
        self.cache_editor_overlay(key, pet, &snapshot);
    }
    fn reconcile_focus(&mut self, pet: &Pet, surface: Surface, snapshot: &Snapshot) {
        let panel_visible = match surface {
            Surface::Companion => pet.embedded_panel_open(),
            Surface::Flyout => pet.flyout_open(),
        };
        let context = if (surface == Surface::Companion && pet.window_level() == 2)
            || (surface == Surface::Flyout && !pet.flyout_open())
        {
            0
        } else if panel_visible {
            if pet.cat_picker.is_some() {
                2
            } else if pet.panel.queue_open {
                4
            } else {
                3
            }
        } else if !pet.panel_open() {
            1
        } else {
            0
        };
        if self.context != Some(context) {
            if context == 0 || (self.context.is_some_and(|old| old >= 2) && context <= 1) {
                self.clear_focus();
            } else {
                self.focus = ROOT;
                self.selection = None;
            }
            self.context = Some(context);
        }
        if !snapshot.focus.contains_key(&self.focus) {
            if !self.active {
                self.editing = false;
            }
            self.focus = snapshot
                .editors
                .keys()
                .next()
                .copied()
                .or_else(|| {
                    snapshot
                        .nodes
                        .iter()
                        .find(|(_, node)| {
                            node.is_selected() == Some(true)
                                || node.toggled() == Some(accesskit::Toggled::True)
                        })
                        .map(|(id, _)| *id)
                })
                .unwrap_or(ROOT);
            self.selection = None;
        }
    }
    pub fn invalidate(&mut self) {
        self.fingerprint = None;
    }
    pub fn update_if_changed(&mut self, pet: &Pet, surface: Surface) -> Option<TreeUpdate> {
        if self.fingerprint == Some(self.semantic_fingerprint(pet, surface)) {
            None
        } else {
            Some(self.update(pet, surface))
        }
    }
    fn semantic_fingerprint(&self, pet: &Pet, surface: Surface) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let p = &pet.panel;
        (
            surface as u8,
            pet.window_level(),
            pet.embedded_panel_open(),
            pet.flyout_open(),
            pet.lang().code(),
        )
            .hash(&mut h);
        (
            pet.clips.version(),
            p.queue.revision(),
            p.query.as_str(),
            &p.tag_edit,
            p.tag_select_all,
            &p.source,
            p.scroll,
            p.sel,
            p.view,
            p.clear_armed,
            p.expanded,
        )
            .hash(&mut h);
        (
            p.queue_open,
            p.queue_sel,
            p.queue_hotkey,
            p.queue_conflict,
            p.queue_target_pending,
            p.queue_status.map(|s| s as u8),
            pet.st.clip_capture,
        )
            .hash(&mut h);
        for entry in p.queue.entries() {
            (entry.id, p.queue.is_completed(entry.id), entry.pinned).hash(&mut h);
        }
        for value in [p.w, p.h, p.off.0, p.off.1, pet.scale()] {
            value.to_bits().hash(&mut h);
        }
        pet.cat_picker
            .as_ref()
            .map(|p| (p.selected.id(), p.mode()))
            .hash(&mut h);
        (
            pet.workbench.open,
            pet.accessibility_status(),
            self.focus.0,
            self.active,
            self.editing,
            &self.selection,
        )
            .hash(&mut h);
        h.finish()
    }
    /// Rebuild before dispatch: queued assistive actions cannot target a deleted,
    /// filtered, scrolled away or now-hidden row from an earlier tree.
    pub fn action(
        &mut self,
        pet: &Pet,
        surface: Surface,
        request: &ActionRequest,
    ) -> Option<Command> {
        if request.target_tree != TreeId::ROOT {
            return None;
        }
        let snapshot = self.snapshot(pet, surface);
        self.reconcile_focus(pet, surface, &snapshot);
        let id = request.target_node;
        if matches!(
            request.action,
            Action::SetValue | Action::Increment | Action::Decrement
        ) {
            if let Some((_, node)) = snapshot
                .nodes
                .iter()
                .find(|(key, node)| *key == id && node.role() == Role::Slider)
            {
                let current = node.numeric_value()?;
                let max = node.max_numeric_value()?;
                let value = match (&request.action, &request.data) {
                    (Action::SetValue, Some(ActionData::NumericValue(value)))
                        if value.is_finite() =>
                    {
                        *value
                    }
                    (Action::Increment, _) => current + 1.0,
                    (Action::Decrement, _) => current - 1.0,
                    _ => return None,
                };
                return Some(Command::ScrollTo {
                    queue: id == NodeId(64),
                    position: value.round().clamp(0.0, max) as usize,
                });
            }
        }
        match request.action {
            Action::Focus => {
                let command = snapshot.focus.get(&id)?.clone();
                self.focus = id;
                self.active = true;
                Some(command)
            }
            Action::Click => {
                let command = snapshot.invoke.get(&id)?.clone();
                self.focus = id;
                self.active = true;
                Some(command)
            }
            Action::SetValue | Action::ReplaceSelectedText => {
                let editor = snapshot.editors.get(&id)?;
                let Some(ActionData::Value(value)) = &request.data else {
                    return None;
                };
                self.focus = id;
                self.active = true;
                if request.action == Action::ReplaceSelectedText {
                    return self.replace(editor, value);
                }
                let value = value
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(editor.limit())
                    .collect::<String>();
                let end = value.chars().count();
                self.selection = Some((id, value.clone(), end, end));
                Some(editor.command(value))
            }
            Action::SetTextSelection => {
                let editor = snapshot.editors.get(&id)?;
                let Some(ActionData::SetTextSelection(selection)) = &request.data else {
                    return None;
                };
                let len = editor.value.chars().count();
                if selection.anchor.node != editor.run
                    || selection.focus.node != editor.run
                    || selection.anchor.character_index > len
                    || selection.focus.character_index > len
                {
                    return None;
                }
                self.focus = id;
                self.active = true;
                self.selection = Some((
                    id,
                    editor.value.clone(),
                    selection.anchor.character_index,
                    selection.focus.character_index,
                ));
                Some(snapshot.focus.get(&id)?.clone())
            }
            Action::ScrollDown | Action::ScrollUp => {
                let (_, node) = snapshot.nodes.iter().find(|(key, _)| *key == id)?;
                if !node.supports_action(request.action) {
                    return None;
                }
                let item = matches!(
                    request.data,
                    Some(ActionData::ScrollUnit(accesskit::ScrollUnit::Item))
                );
                Some(Command::Navigation(match (request.action, item) {
                    (Action::ScrollDown, true) => NavKey::Down,
                    (Action::ScrollUp, true) => NavKey::Up,
                    (Action::ScrollDown, false) => NavKey::PageDown,
                    _ => NavKey::PageUp,
                }))
            }
            _ => None,
        }
    }
    pub fn move_focus(&mut self, pet: &Pet, surface: Surface, reverse: bool) -> Option<Command> {
        let snapshot = self.snapshot(pet, surface);
        self.reconcile_focus(pet, surface, &snapshot);
        let ids: Vec<_> = snapshot
            .nodes
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| snapshot.focus.contains_key(id))
            .collect();
        if ids.is_empty() {
            return None;
        }
        let index = ids.iter().position(|id| *id == self.focus);
        let next = match index {
            Some(i) if reverse => (i + ids.len() - 1) % ids.len(),
            Some(i) => (i + 1) % ids.len(),
            None if reverse => ids.len() - 1,
            None => 0,
        };
        self.focus = ids[next];
        self.active = true;
        self.editing = false;
        snapshot.focus.get(&self.focus).cloned()
    }
    pub fn activate(&mut self, pet: &Pet, surface: Surface) -> Option<Command> {
        self.sync_focus(pet, surface);
        self.snapshot(pet, surface).invoke.get(&self.focus).cloned()
    }
    pub fn text_input(&mut self, pet: &Pet, surface: Surface, text: &str) -> Option<Command> {
        self.sync_focus(pet, surface);
        if !self.active && !self.editing {
            return None;
        }
        if pet.cat_picker.is_some() && self.context == Some(2) {
            return match text {
                "1" => Some(Command::Preview(0)),
                "2" => Some(Command::Preview(1)),
                "3" => Some(Command::Preview(2)),
                "4" => Some(Command::Preview(3)),
                _ => None,
            };
        }
        let editor = self
            .snapshot(pet, surface)
            .editors
            .get(&self.focus)?
            .clone();
        self.replace(&editor, text)
    }
    pub fn select_all(&mut self, pet: &Pet, surface: Surface) -> bool {
        self.sync_focus(pet, surface);
        let snapshot = self.snapshot(pet, surface);
        self.reconcile_focus(pet, surface, &snapshot);
        if !self.active {
            let Some(id) = snapshot.editors.keys().next().copied() else {
                return false;
            };
            self.focus = id;
            self.editing = true;
        }
        let Some(editor) = snapshot.editors.get(&self.focus) else {
            return false;
        };
        self.selection = Some((
            self.focus,
            editor.value.clone(),
            0,
            editor.value.chars().count(),
        ));
        true
    }
    pub fn backspace(&mut self, pet: &Pet, surface: Surface) -> Option<Command> {
        self.sync_focus(pet, surface);
        if !self.active && !self.editing {
            return None;
        }
        let editor = self
            .snapshot(pet, surface)
            .editors
            .get(&self.focus)?
            .clone();
        let (a, b) = self.range(&editor);
        if a == b {
            self.selection = Some((self.focus, editor.value.clone(), a.saturating_sub(1), b));
        }
        self.replace(&editor, "")
    }
    pub fn editor_focused(&mut self, pet: &Pet, surface: Surface) -> bool {
        self.sync_focus(pet, surface);
        (self.active || self.editing)
            && self
                .snapshot(pet, surface)
                .editors
                .contains_key(&self.focus)
    }
    pub fn scroll_key(
        &mut self,
        pet: &Pet,
        surface: Surface,
        key: NavKey,
    ) -> (bool, Option<Command>) {
        self.sync_focus(pet, surface);
        if !self.active {
            return (false, None);
        }
        let snapshot = self.snapshot(pet, surface);
        let Some((id, node)) = snapshot
            .nodes
            .iter()
            .find(|(id, node)| *id == self.focus && node.role() == Role::Slider)
        else {
            return (false, None);
        };
        let current = node.numeric_value().unwrap_or(0.0);
        let max = node.max_numeric_value().unwrap_or(0.0);
        let page = node.numeric_value_jump().unwrap_or(1.0);
        let value = match key {
            NavKey::Home => 0.0,
            NavKey::End => max,
            NavKey::Up | NavKey::Left => current - 1.0,
            NavKey::Down | NavKey::Right => current + 1.0,
            NavKey::PageUp => current - page,
            NavKey::PageDown => current + page,
            _ => return (false, None),
        };
        (
            true,
            Some(Command::ScrollTo {
                queue: *id == NodeId(64),
                position: value.clamp(0.0, max) as usize,
            }),
        )
    }
    /// Edit a focused accessible field without forwarding Delete or cursor
    /// keys to history actions. Indices match the TextRun Unicode scalars.
    pub fn editor_key(
        &mut self,
        pet: &Pet,
        surface: Surface,
        key: NavKey,
        shift: bool,
    ) -> (bool, Option<Command>) {
        self.sync_focus(pet, surface);
        if !self.active && !self.editing {
            return (false, None);
        }
        let snapshot = self.snapshot(pet, surface);
        let Some(editor) = snapshot.editors.get(&self.focus) else {
            return (false, None);
        };
        let len = editor.value.chars().count();
        let (a, b) = self.range(editor);
        match key {
            NavKey::Backspace => return (true, self.backspace(pet, surface)),
            NavKey::Delete => {
                self.selection = Some((
                    self.focus,
                    editor.value.clone(),
                    a,
                    if a == b { (b + 1).min(len) } else { b },
                ));
                return (true, self.replace(editor, ""));
            }
            NavKey::SelectAll => {
                self.selection = Some((self.focus, editor.value.clone(), 0, len));
            }
            NavKey::Left | NavKey::Right | NavKey::Home | NavKey::End => {
                let (anchor, focus) = self
                    .selection
                    .as_ref()
                    .filter(|(id, value, _, _)| *id == self.focus && *value == editor.value)
                    .map(|(_, _, a, b)| (*a, *b))
                    .unwrap_or(editor.selection);
                let next = match key {
                    NavKey::Home => 0,
                    NavKey::End => len,
                    NavKey::Left if !shift && a != b => a,
                    NavKey::Right if !shift && a != b => b,
                    NavKey::Left => focus.saturating_sub(1),
                    _ => (focus + 1).min(len),
                };
                self.selection = Some((
                    self.focus,
                    editor.value.clone(),
                    if shift { anchor } else { next },
                    next,
                ));
            }
            _ => return (false, None),
        }
        (true, Some(Command::Focus))
    }
    fn range(&self, editor: &Editor) -> (usize, usize) {
        self.selection
            .as_ref()
            .filter(|(id, value, _, _)| *id == self.focus && value == &editor.value)
            .map(|(_, _, a, b)| ((*a).min(*b), (*a).max(*b)))
            .unwrap_or_else(|| {
                (
                    editor.selection.0.min(editor.selection.1),
                    editor.selection.0.max(editor.selection.1),
                )
            })
    }
    fn replace(&mut self, editor: &Editor, text: &str) -> Option<Command> {
        let (a, b) = self.range(editor);
        let chars: Vec<_> = editor.value.chars().collect();
        let insert: String = text
            .chars()
            .filter(|c| !c.is_control())
            .take(editor.limit().saturating_sub(chars.len() - (b - a)))
            .collect();
        let value: String = chars[..a]
            .iter()
            .chain(insert.chars().collect::<Vec<_>>().iter())
            .chain(chars[b..].iter())
            .collect();
        let caret = a + insert.chars().count();
        self.selection = Some((self.focus, value.clone(), caret, caret));
        Some(editor.command(value))
    }
    fn snapshot(&mut self, pet: &Pet, surface: Surface) -> Snapshot {
        #[cfg(test)]
        {
            self.snapshot_builds += 1;
        }
        let revisions = (pet.clips.version(), pet.panel.queue.revision());
        if self.revisions != Some(revisions) {
            let history: BTreeSet<_> = (0..pet.clips.len())
                .filter_map(|index| pet.clips.by_index(index))
                .map(|clip| clip.id)
                .collect();
            let queue: BTreeSet<_> = pet
                .panel
                .queue
                .entries()
                .iter()
                .map(|clip| clip.id)
                .collect();
            self.ids.retain(|(queued, id, _), _| {
                if *queued {
                    queue.contains(id)
                } else {
                    history.contains(id)
                }
            });
            self.revisions = Some(revisions);
        }
        let lang = pet.lang();
        let a = |key| i18n::accessibility(lang, key);
        let size = if surface == Surface::Flyout {
            pet.flyout_size()
        } else {
            pet.canvas_size()
        };
        let mut s = Snapshot::new(
            a(A::Companion),
            lang.code(),
            bounds(0.0, 0.0, size.0 as f32, size.1 as f32),
        );
        let visible = match surface {
            Surface::Companion => pet.window_level() != 2,
            Surface::Flyout => pet.flyout_open(),
        };
        if !visible {
            return s;
        }
        if visible {
            if let Some(status) = pet.accessibility_status() {
                let mut node = Node::new(Role::Status);
                node.set_label(summary(status));
                node.set_live(accesskit::Live::Polite);
                s.add(ROOT, NodeId(90), node, None, None);
            }
        }
        let panel_visible = match surface {
            Surface::Companion => pet.embedded_panel_open(),
            Surface::Flyout => pet.flyout_open(),
        };
        if !panel_visible {
            if surface == Surface::Companion && pet.window_level() != 2 && !pet.panel_open() {
                for (index, (x, w)) in crate::render::COMPANION_BUTTONS.into_iter().enumerate() {
                    let (label, command) = if index == 0 {
                        (Msg::CompanionChoose, Command::OpenGallery)
                    } else {
                        (Msg::CompanionClipboard, Command::OpenHistory)
                    };
                    let scale = pet.scale();
                    s.button(
                        ROOT,
                        NodeId(2 + index as u64),
                        i18n::t(lang, label),
                        bounds(x * scale, 6.0 * scale, w * scale, 30.0 * scale),
                        command,
                    );
                }
                s.button(
                    ROOT,
                    NodeId(4),
                    a(A::PetCat),
                    bounds(
                        44.0 * pet.scale(),
                        64.0 * pet.scale(),
                        152.0 * pet.scale(),
                        174.0 * pet.scale(),
                    ),
                    Command::PetCat,
                );
            }
            return s;
        }
        let l = pet.panel.active_layout();
        if let Some(picker) = &pet.cat_picker {
            for (index, kind) in CatKind::ALL.into_iter().enumerate() {
                let mut node = Node::new(Role::RadioButton);
                node.set_label(kind.name(lang));
                node.set_description(format!("{} {}", kind.description(lang), kind.persona(lang)));
                node.set_toggled((kind == picker.selected).into());
                node.set_bounds(bounds(
                    l.card_x + 12.0 + (index % 4) as f32 * 144.0,
                    l.card_y + 50.0 + (index / 4) as f32 * 108.0,
                    138.0,
                    102.0,
                ));
                s.add(
                    ROOT,
                    NodeId(100 + index as u64),
                    node,
                    Some(Command::SelectCat(kind)),
                    Some(Command::Focus),
                );
            }
            for (index, (x, w, label)) in [
                (12.0, 68.0, PickerText::Idle),
                (86.0, 72.0, PickerText::Copy),
                (164.0, 68.0, PickerText::Sleep),
                (238.0, 74.0, PickerText::Petting),
            ]
            .into_iter()
            .enumerate()
            {
                let mut node = Node::new(Role::RadioButton);
                node.set_label(i18n::picker(lang, label));
                node.set_toggled((picker.mode() == index as u8).into());
                node.set_bounds(bounds(l.card_x + x, l.card_y + 528.0, w, 30.0));
                s.add(
                    ROOT,
                    NodeId(120 + index as u64),
                    node,
                    Some(Command::Preview(index as u8)),
                    Some(Command::Focus),
                );
            }
            s.button(
                ROOT,
                NodeId(125),
                i18n::picker(lang, PickerText::Apply),
                bounds(l.card_x + 318.0, l.card_y + 528.0, 178.0, 30.0),
                Command::ApplyCat,
            );
            s.button(
                ROOT,
                NodeId(126),
                i18n::picker(lang, PickerText::Close),
                bounds(l.card_x + 502.0, l.card_y + 528.0, 86.0, 30.0),
                Command::Close,
            );
            return s;
        }
        // Legacy workbench has no application entry point; never expose its saved drafts.
        if pet.workbench.open {
            return s;
        }
        if !pet.panel.queue_open {
            for (id, x, msg, command) in [
                (10, l.btn_view_x, Msg::TipView, Command::ToggleView),
                (11, l.btn_filter_x, Msg::TipFilter, Command::CycleSource),
                (
                    12,
                    l.btn_pause_x,
                    if pet.st.clip_capture {
                        Msg::TipPause
                    } else {
                        Msg::TipResume
                    },
                    Command::ToggleCapture,
                ),
                (13, l.btn_clear_x, Msg::TipClear, Command::ClearHistory),
                (14, l.btn_lang_x, Msg::TipLang, Command::ToggleLanguage),
                (15, l.btn_close_x, Msg::TipClose, Command::Close),
            ] {
                s.button(
                    ROOT,
                    NodeId(id),
                    i18n::t(lang, msg),
                    bounds(x, l.btn_y, panel::BTN, panel::BTN),
                    command,
                );
            }
            for (id, value) in [
                (
                    10,
                    if pet.panel.view == 0 {
                        a(A::ListView)
                    } else {
                        a(A::CardView)
                    },
                ),
                (11, pet.panel.source.as_deref().unwrap_or(a(A::SourceAll))),
                (14, lang.short_label()),
            ] {
                s.nodes
                    .iter_mut()
                    .find(|(key, _)| *key == NodeId(id))
                    .unwrap()
                    .1
                    .set_value(summary(value));
            }
            if pet.panel.clear_armed {
                s.nodes
                    .iter_mut()
                    .find(|(id, _)| *id == NodeId(13))
                    .unwrap()
                    .1
                    .set_description(i18n::t(lang, Msg::ToastClearConfirm));
            }
            let (id, value, command, label) = if let Some((id, draft)) = &pet.panel.tag_edit {
                (
                    Some(*id),
                    draft.as_str(),
                    Command::BeginTags(*id),
                    a(A::Tags),
                )
            } else {
                (
                    None,
                    pet.panel.query.as_str(),
                    Command::BeginSearch,
                    a(A::Search),
                )
            };
            let editor_id = if let Some(id) = id {
                self.row_id(false, id, 7)
            } else {
                NodeId(40)
            };
            let run = if let Some(id) = id {
                self.row_id(false, id, 8)
            } else {
                NodeId(41)
            };
            let mut node = Node::new(if id.is_some() {
                Role::TextInput
            } else {
                Role::SearchInput
            });
            node.set_label(label);
            node.set_value(value);
            node.set_bounds(bounds(l.search_x, l.search_y, l.search_w, l.search_h));
            node.add_action(Action::SetValue);
            node.add_action(Action::ReplaceSelectedText);
            node.add_action(Action::SetTextSelection);
            let len = value.chars().count();
            let (anchor, focus) = self
                .selection
                .as_ref()
                .filter(|(key, text, _, _)| *key == editor_id && text == value)
                .map(|(_, _, a, b)| (*a, *b))
                .unwrap_or(if id.is_some() && pet.panel.tag_select_all {
                    (0, len)
                } else {
                    (len, len)
                });
            let editor = Editor {
                id,
                value: value.into(),
                run,
                selection: (anchor, focus),
            };
            node.set_text_selection(TextSelection {
                anchor: TextPosition {
                    node: run,
                    character_index: anchor,
                },
                focus: TextPosition {
                    node: run,
                    character_index: focus,
                },
            });
            s.add(ROOT, editor_id, node, None, Some(command));
            let mut text = Node::new(Role::TextRun);
            text.set_value(value);
            text.set_character_lengths(
                value
                    .chars()
                    .map(|c| c.len_utf8() as u8)
                    .collect::<Vec<_>>(),
            );
            text.set_bounds(bounds(l.search_x, l.search_y, l.search_w, l.search_h));
            s.add(editor_id, run, text, None, None);
            s.editors.insert(editor_id, editor);
            let visible = pet.panel.visible(&pet.clips);
            let mut list = Node::new(Role::ListBox);
            list.set_label(i18n::t(lang, Msg::PanelTitle));
            list.set_bounds(bounds(l.row_x, l.rows_y, l.row_w, l.rows as f32 * l.row_h));
            list.set_scroll_y_min(0.0);
            list.set_scroll_y_max(visible.len().saturating_sub(l.rows) as f64);
            list.set_scroll_y(pet.panel.scroll as f64);
            if pet.panel.scroll > 0 {
                list.add_action(Action::ScrollUp);
            }
            if pet.panel.scroll + l.rows < visible.len() {
                list.add_action(Action::ScrollDown);
            }
            s.add(ROOT, NodeId(50), list, None, None);
            if visible.len() > l.rows {
                s.scrollbar(
                    NodeId(53),
                    a(A::ScrollHistory),
                    bounds(
                        l.card_x + l.card_w - 7.0,
                        l.rows_y + 2.0,
                        3.5,
                        l.row_h * l.rows as f32 - 4.0,
                    ),
                    pet.panel.scroll,
                    visible.len() - l.rows,
                    l.rows,
                );
            }
            for (index, clip) in visible
                .iter()
                .enumerate()
                .skip(pet.panel.scroll)
                .take(l.rows)
            {
                let y = l.rows_y + (index - pet.panel.scroll) as f32 * l.row_h;
                let row = self.row_id(false, clip.id, 0);
                let mut node = Node::new(Role::ListBoxOption);
                node.set_label(clip_label(pet, clip));
                node.set_selected(index == pet.panel.sel);
                node.set_position_in_set(index + 1);
                node.set_size_of_set(visible.len());
                node.set_bounds(bounds(l.row_x, y, l.row_w, l.row_h));
                let meta = format!(
                    "{} {}",
                    summary(clip.source.as_deref().unwrap_or("")),
                    summary(&clip.tags.join(", "))
                );
                if !meta.trim().is_empty() {
                    node.set_description(meta);
                }
                s.add(
                    NodeId(50),
                    row,
                    node,
                    Some(Command::SelectClip(clip.id)),
                    Some(Command::SelectClip(clip.id)),
                );
                let right = l.row_x + l.row_w;
                let copy = self.row_id(false, clip.id, 6);
                let cluster = if pet.panel.expanded == Some(clip.id) {
                    3.0 * panel::ACT_ZONE
                } else {
                    panel::OVF_ZONE + panel::PIN_ZONE
                };
                s.button(
                    row,
                    copy,
                    a(A::Copy),
                    bounds(l.row_x, y, l.row_w - cluster, l.row_h),
                    Command::Copy(clip.id),
                );
                if pet.panel.expanded == Some(clip.id) {
                    for (slot, offset, label, command) in [
                        (3, 3.0, A::Tags, Command::EditTags(clip.id)),
                        (4, 2.0, A::PasteText, Command::PasteText(clip.id)),
                        (5, 1.0, A::Delete, Command::Delete(clip.id)),
                    ] {
                        if slot == 4 && clip.image.is_some() {
                            continue;
                        }
                        let id = self.row_id(false, clip.id, slot);
                        s.button(
                            row,
                            id,
                            a(label),
                            bounds(
                                right - offset * panel::ACT_ZONE,
                                y,
                                panel::ACT_ZONE,
                                l.row_h,
                            ),
                            command,
                        );
                    }
                } else {
                    let pin = self.row_id(false, clip.id, 1);
                    s.button(
                        row,
                        pin,
                        i18n::t(
                            lang,
                            if clip.pinned {
                                Msg::TipUnpin
                            } else {
                                Msg::TipPin
                            },
                        ),
                        bounds(
                            right - panel::OVF_ZONE - panel::PIN_ZONE,
                            y,
                            panel::PIN_ZONE,
                            l.row_h,
                        ),
                        Command::TogglePin(clip.id),
                    );
                    s.nodes
                        .iter_mut()
                        .find(|(id, _)| *id == pin)
                        .unwrap()
                        .1
                        .set_toggled(clip.pinned.into());
                    let more = self.row_id(false, clip.id, 2);
                    s.button(
                        row,
                        more,
                        a(A::More),
                        bounds(right - panel::OVF_ZONE, y, panel::OVF_ZONE, l.row_h),
                        Command::More(clip.id),
                    );
                }
            }
            if visible.is_empty() {
                s.label(
                    NodeId(51),
                    i18n::t(
                        lang,
                        if !pet.st.clip_capture && pet.clips.is_empty() {
                            Msg::PausedEmpty
                        } else if pet.clips.is_empty() {
                            Msg::PanelEmpty
                        } else {
                            Msg::PanelNoMatch
                        },
                    ),
                    bounds(l.row_x, l.rows_y, l.row_w, l.row_h),
                );
            }
            s.label(
                NodeId(52),
                &i18n::clip_count(lang, pet.clips.len(), pet.clips.pinned_count()),
                bounds(l.row_x, l.footer_y, l.row_w, 15.0),
            );
        } else {
            let queue = &pet.panel.queue;
            let rows = ((l.footer_y - 46.0 - l.rows_y) / 22.0).max(1.0) as usize;
            let mut list = Node::new(Role::ListBox);
            list.set_label(i18n::queue_button(lang, NavKey::QueueView, false));
            list.set_bounds(bounds(l.row_x, l.rows_y, l.row_w, rows as f32 * 22.0));
            list.set_scroll_y_min(0.0);
            list.set_scroll_y_max(queue.entries().len().saturating_sub(rows) as f64);
            list.set_scroll_y(pet.panel.queue_start() as f64);
            if pet.panel.queue_start() > 0 {
                list.add_action(Action::ScrollUp);
            }
            if pet.panel.queue_start() + rows < queue.entries().len() {
                list.add_action(Action::ScrollDown);
            }
            s.add(ROOT, NodeId(63), list, None, None);
            if queue.entries().len() > rows {
                s.scrollbar(
                    NodeId(64),
                    a(A::ScrollQueue),
                    bounds(
                        l.card_x + l.card_w - 7.0,
                        l.rows_y + 2.0,
                        3.5,
                        22.0 * rows as f32 - 4.0,
                    ),
                    pet.panel.queue_start(),
                    queue.entries().len() - rows,
                    rows,
                );
            }
            s.label(
                NodeId(60),
                &i18n::queue_progress(lang, queue.pending_count(), queue.entries().len()),
                bounds(l.row_x, l.btn_y, l.row_w, 20.0),
            );
            s.button(
                ROOT,
                NodeId(61),
                a(A::ChangeShortcut),
                bounds(l.search_x, l.search_y, l.search_w, l.search_h),
                Command::Navigation(NavKey::QueueShortcut),
            );
            s.nodes
                .iter_mut()
                .find(|(id, _)| *id == NodeId(61))
                .unwrap()
                .1
                .set_value(format!(
                    "{} · {}",
                    crate::hotkey::queue_hotkey(pet.panel.queue_hotkey).display(),
                    i18n::queue_text(lang, pet.panel.queue_shortcut_status())
                ));
            for (row, (index, clip)) in queue
                .entries()
                .iter()
                .enumerate()
                .skip(pet.panel.queue_start())
                .enumerate()
            {
                let y = l.rows_y + row as f32 * 22.0;
                if y + 22.0 > l.footer_y - 46.0 {
                    break;
                }
                let id = self.row_id(true, clip.id, 0);
                let mut node = Node::new(Role::ListBoxOption);
                node.set_label(clip_label(pet, clip));
                node.set_selected(
                    index
                        == pet
                            .panel
                            .queue_sel
                            .min(queue.entries().len().saturating_sub(1)),
                );
                node.set_bounds(bounds(l.row_x, y, l.row_w, 21.0));
                node.set_position_in_set(index + 1);
                node.set_size_of_set(queue.entries().len());
                node.set_state_description(a(if queue.is_completed(clip.id) {
                    A::QueueDone
                } else {
                    A::QueuePending
                }));
                node.set_description(a(if queue.is_completed(clip.id) {
                    A::QueueDone
                } else {
                    A::QueuePending
                }));
                s.add(
                    NodeId(63),
                    id,
                    node,
                    Some(Command::SelectQueue(clip.id)),
                    Some(Command::SelectQueue(clip.id)),
                );
            }
            if let Some(status) = pet.panel.queue_status.or_else(|| {
                pet.panel
                    .queue_target_pending
                    .then_some(i18n::QueueText::Target)
            }) {
                let text = if matches!(status, i18n::QueueText::Target) {
                    i18n::queue_target(
                        lang,
                        &crate::hotkey::queue_hotkey(pet.panel.queue_hotkey).display(),
                    )
                } else {
                    i18n::queue_text(lang, status).to_owned()
                };
                s.label(
                    NodeId(62),
                    &text,
                    bounds(l.row_x, l.footer_y, l.row_w, 15.0),
                );
            }
        }
        for (key, x, y, w) in pet.panel.queue_buttons() {
            let id = match key {
                NavKey::QueueAdd => 70,
                NavKey::QueueView => 71,
                NavKey::Left => 72,
                NavKey::Right => 73,
                NavKey::Delete => 74,
                NavKey::QueueReset => 75,
                NavKey::Enter => 76,
                NavKey::QueueReplay => 77,
                NavKey::QueueCombine => 78,
                _ => continue,
            };
            s.button(
                ROOT,
                NodeId(id),
                i18n::queue_button(lang, key, pet.panel.queue_open),
                bounds(x, y, w, if pet.panel.queue_open { 21.0 } else { 15.0 }),
                Command::Navigation(key),
            );
        }
        s
    }
}

#[cfg(test)]
#[path = "accessibility_tests.rs"]
mod tests;
