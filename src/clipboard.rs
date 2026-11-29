//! Clipboard history: the platform-agnostic clip store. Backends feed copied
//! text and images in via [`ClipStore::add_copy`] and [`ClipStore::add_image`] (Win32 clipboard listener on native,
//! arboard polling on portable) and ask for text to put back on the clipboard
//! when the user picks a clip from the panel. Persisted as JSON next to
//! `state.json`. Everything stays local — there is no network code.

use crate::clip_image::{ClipImage, PreparedImage};
use serde::{Deserialize, Serialize};
use std::cell::OnceCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Most unpinned clips kept in history (oldest evicted first).
pub const MAX_HISTORY: usize = 100;
/// Most pinned clips (pin attempts beyond this are ignored).
pub const MAX_PINNED: usize = 100;
/// Clips larger than this many bytes are ignored entirely (a clipboard pet
/// is not a paste-bin; truncating would corrupt a later paste).
pub const MAX_TEXT: usize = 256 * 1024;
/// Cap on a clip's optional rich formats (HTML + base64 RTF), independent of
/// [`MAX_TEXT`]. On overflow the rich formats are dropped but the plain clip is
/// kept — a paste still works, it just loses the formatting (ADR-0014).
pub const MAX_RICH: usize = 1024 * 1024;
/// Most delete operations kept for undo (session-only, not persisted).
const MAX_UNDO: usize = 20;
pub const MAX_TAGS: usize = 8;
pub const MAX_TAG_CHARS: usize = 24;
/// Total encoded image budget, including pinned images.
const MAX_STORED_IMAGES: usize = 64 * 1024 * 1024;

/// Commas or whitespace separate tags; # is optional. Reject oversized input
/// rather than silently dropping the user's tags. Dedupe case-insensitively.
pub fn parse_tags(input: &str) -> Option<Vec<String>> {
    let mut tags: Vec<String> = Vec::new();
    for token in input.split(|c: char| c == ',' || c.is_whitespace()) {
        let tag = token.trim_start_matches('#');
        if tag.is_empty() { continue; }
        if tag.chars().count() > MAX_TAG_CHARS || tag.chars().any(char::is_control) { return None; }
        if !tags.iter().any(|t| eq_ci(t, tag)) { tags.push(tag.to_string()); }
        if tags.len() > MAX_TAGS { return None; }
    }
    Some(tags)
}

/// Optional rich clipboard formats kept alongside a clip's plain [`Clip::text`]
/// (ADR-0014). Opaque to the core — backends encode/decode the OS formats. The
/// plain text is the source of truth for text search, preview and de-dupe;
/// these are only re-emitted when the user pastes with formatting preserved.
/// Captured on Windows + macOS; Linux leaves them `None` (arboard is text-only).
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq, Debug)]
pub struct RichFormats {
    /// CF_HTML (Windows) / `public.html` (macOS) blob, stored verbatim.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// RTF bytes, base64-encoded (serde_json bloats raw `Vec<u8>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rtf_b64: Option<String>,
}

impl RichFormats {
    pub fn is_empty(&self) -> bool {
        self.html.is_none() && self.rtf_b64.is_none()
    }

    /// Total encoded size, for the [`MAX_RICH`] cap.
    pub(crate) fn byte_len(&self) -> usize {
        self.html.as_ref().map_or(0, String::len) + self.rtf_b64.as_ref().map_or(0, String::len)
    }
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Clip {
    pub id: u64,
    pub text: String,
    /// Source application name (e.g. "Code", "chrome"), when the backend
    /// could determine it. Used for the fish badge and the row meta line.
    pub source: Option<String>,
    pub pinned: bool,
    /// Unix seconds of the last copy of this text.
    pub ts: u64,
    /// Original rich formats (HTML/RTF), when the backend captured them and the
    /// platform supports them. `None` for old clips, plain copies and Linux.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub formats: Option<RichFormats>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<ClipImage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ocr_text: Option<String>,
    /// Session-only capture/restore generation. Late work cannot cross a delete and undo.
    #[serde(skip)]
    pub image_generation: u64,
    #[serde(skip, default)]
    thumbnail: OnceCell<Option<tiny_skia::Pixmap>>,
    /// Memoized [`Clip::flattened`] result. `text` never changes after
    /// construction, but `flattened()` is called once per visible panel row
    /// on every ~33ms render tick while the panel is open — caching avoids
    /// redoing the whitespace-collapse work for unchanged text every frame.
    #[serde(skip, default)]
    flat: OnceCell<String>,
}

// ---- base64 (inline; no crate, per the "no heavy deps" golden rule) ---------

pub const MAX_OCR_TEXT: usize = 64 * 1024;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 (with `=` padding). Used by backends to stash RTF bytes in
/// [`RichFormats::rtf_b64`] without bloating the JSON into an integer array.
pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(B64[(n >> 18 & 63) as usize] as char);
        out.push(B64[(n >> 12 & 63) as usize] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6 & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[(n & 63) as usize] as char } else { '=' });
    }
    out
}

/// Inverse of [`b64_encode`]. Ignores whitespace and `=` padding; returns
/// `None` on any non-base64 byte. Accepts both padded and unpadded input.
pub fn b64_decode(s: &str) -> Option<Vec<u8>> {
    // Image payloads contain millions of mixed-case digits. A lookup avoids
    // an unpredictable range-match branch for every byte without changing
    // the legacy whitespace/padding acceptance rules.
    const fn table() -> [u8; 256] {
        let mut values = [255; 256];
        let mut i = 0;
        while i < B64.len() { values[B64[i] as usize] = i as u8; i += 1; }
        values
    }
    const VALUES: [u8; 256] = table();
    let bytes: Vec<u8> = s.bytes().filter(|&b| !b.is_ascii_whitespace() && b != b'=').collect();
    let mut out = Vec::with_capacity(bytes.len() / 4 * 3);
    for chunk in bytes.chunks(4) {
        if chunk.len() == 1 {
            return None; // a lone trailing sextet can't be a byte
        }
        let mut n = 0u32;
        for &c in chunk {
            let value = VALUES[c as usize];
            if value == 255 { return None; }
            n = (n << 6) | u32::from(value);
        }
        let bits = chunk.len() * 6;
        n <<= 24 - bits;
        out.push((n >> 16 & 0xFF) as u8);
        if bits >= 16 {
            out.push((n >> 8 & 0xFF) as u8);
        }
        if bits >= 24 {
            out.push((n & 0xFF) as u8);
        }
    }
    Some(out)
}

/// Collapses runs of whitespace to a single space, up to `cap` characters.
fn collapse_whitespace(chars: impl Iterator<Item = char>, cap: usize) -> String {
    let mut out = String::new();
    // Cap on characters, not bytes: a byte cap truncates multi-byte scripts
    // (Hangul/CJK are 3 bytes/char) to roughly a third of the intended length.
    let mut count = 0usize;
    let mut last_space = false;
    for c in chars {
        if count >= cap {
            break;
        }
        if c.is_whitespace() {
            if !last_space {
                out.push(' ');
                count += 1;
            }
            last_space = true;
        } else {
            out.push(c);
            count += 1;
            last_space = false;
        }
    }
    out
}

impl Clip {
    pub fn thumbnail(&self) -> Option<&tiny_skia::Pixmap> {
        self.thumbnail.get_or_init(|| self.image.as_ref().and_then(ClipImage::thumbnail)).as_ref()
    }

    /// Single-line preview: first non-empty line, whitespace collapsed.
    pub fn preview(&self) -> String {
        let line = self
            .text
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("");
        collapse_whitespace(line.trim().chars().take(120), 120)
    }

    /// One-line view of the **whole** clip for the panel list: every line is
    /// joined and all whitespace runs (newlines included) collapse to single
    /// spaces, so a multi-line clip shows content past its first line — you
    /// see more of what a clip actually holds. Capped generously; the row
    /// truncates it to the available width.
    pub fn flattened(&self) -> &str {
        self.flat
            .get_or_init(|| collapse_whitespace(self.text.trim().chars(), 200))
    }
}

pub fn now_ts() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Default)]
pub struct ClipStore {
    /// Newest first.
    items: Vec<Clip>,
    next_id: u64,
    pub dirty: bool,
    /// Recently deleted clips, one entry per delete/clear operation, newest
    /// last. Session-only: lets the panel undo an accidental delete. A bounded
    /// FIFO ring — oldest evicted from the front — so a `VecDeque` keeps both
    /// ends O(1).
    undo: VecDeque<Vec<Clip>>,
    /// Monotonic mutation counter; bumps whenever the list could look
    /// different, so the panel's cached filtered view knows to recompute.
    version: u64,
    /// Count of pinned items, kept in sync at every site that can change a
    /// clip's pinned flag or remove a clip — avoids an O(n) rescan on the
    /// panel's every-frame footer render (`pinned_count`).
    pinned: usize,
}

#[derive(Deserialize, Default)]
struct ClipsFile {
    clips: Vec<Clip>,
}

/// Borrowing twin of [`ClipsFile`] so saving doesn't clone every clip.
#[derive(Serialize)]
struct ClipsOut<'a> {
    clips: &'a [Clip],
}

/// Case-folded chars of `s` (per-char lowercase, no allocation).
fn fold(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars().flat_map(char::to_lowercase)
}

/// Allocation-free case-insensitive string equality.
pub(crate) fn eq_ci(a: &str, b: &str) -> bool {
    fold(a).eq(fold(b))
}

/// Allocation-free case-insensitive substring test; the panel search runs
/// this against every clip, so it must not lowercase whole clip texts into
/// fresh `String`s.
fn contains_ci(hay: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return true;
    }
    let mut start = hay.char_indices();
    loop {
        let mut h = fold(start.as_str());
        let mut n = fold(needle);
        loop {
            match (n.next(), h.next()) {
                (None, _) => return true,
                (Some(nc), Some(hc)) if nc == hc => continue,
                _ => break,
            }
        }
        if start.next().is_none() {
            return false;
        }
    }
}

// Search-ranking weights (see [`match_score`] / [`ClipStore::filtered_indices`]).
const PREFIX_BONUS: u32 = 2000; // match at the very start of the field
const WORD_BONUS: u32 = 1000; // match right after a non-alphanumeric char
const EARLY_SPAN: u32 = 500; // earlier matches score up to this much more
const PHRASE_BONUS: i64 = 4000; // the whole multi-token query appears contiguously

/// Allocation-free relevance score of `needle` within `hay` (higher is more
/// relevant), or `None` when `needle` does not occur. Like [`contains_ci`] it
/// folds char-by-char without allocating, but also reports *where* the first
/// match lands so the panel can rank: a prefix beats a word-start beats a
/// mid-word hit, and earlier positions beat later ones.
fn match_score(hay: &str, needle: &str) -> Option<u32> {
    if needle.is_empty() {
        return Some(0);
    }
    let mut prev: Option<char> = None;
    let mut start = hay.char_indices();
    let mut pos: u32 = 0;
    loop {
        let mut h = fold(start.as_str());
        let mut n = fold(needle);
        let matched = loop {
            match (n.next(), h.next()) {
                (None, _) => break true,
                (Some(nc), Some(hc)) if nc == hc => continue,
                _ => break false,
            }
        };
        if matched {
            let boundary = match prev {
                None => PREFIX_BONUS,
                Some(p) if !p.is_alphanumeric() => WORD_BONUS,
                _ => 0,
            };
            return Some(boundary + EARLY_SPAN.saturating_sub(pos));
        }
        match start.next() {
            Some((_, c)) => {
                prev = Some(c);
                pos += 1;
            }
            None => return None,
        }
    }
}

fn clips_file() -> Option<PathBuf> {
    crate::state::config_dir().map(|d| d.join("clips.json"))
}

impl ClipStore {
    pub fn load() -> ClipStore {
        let items = clips_file()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str::<ClipsFile>(&s).ok())
            .map(|f| f.clips)
            .unwrap_or_default();
        ClipStore::from_items(items)
    }

    fn from_items(mut items: Vec<Clip>) -> ClipStore {
        // Validate persisted images before they can be rendered or re-emitted.
        let mut image_bytes = 0usize;
        items.retain_mut(|c| {
            c.tags = parse_tags(&c.tags.join(",")).unwrap_or_default();
            if c.image.is_none() || c.ocr_text.as_ref().is_some_and(|t| t.len() > MAX_OCR_TEXT || t.trim().is_empty()) {
                c.ocr_text = None;
            }
            if let Some(image) = &c.image {
                image_bytes = image_bytes.saturating_add(image.png_b64.len());
                if image_bytes > MAX_STORED_IMAGES { return false; }
                let Some(pixels) = image.pixmap() else { return false };
                c.thumbnail = OnceCell::from(crate::clip_image::thumbnail_pixels(&pixels));
                true
            } else {
                !c.text.trim().is_empty() && c.text.len() <= MAX_TEXT
            }
        });
        // A hand-edited/corrupt clips.json can carry duplicate ids or an id at
        // the very top of the u64 range. Either breaks the invariant that
        // get/delete/toggle_pin rely on — next_id is a fresh, unique id greater
        // than every existing one — so renumber sequentially in those cases.
        // (A plain saturating add would leave next_id == u64::MAX, which the
        // next copy would reuse and then overflow incrementing.)
        let max_id = items.iter().map(|c| c.id).max().unwrap_or(0);
        let mut seen = std::collections::HashSet::with_capacity(items.len());
        let unique = items.iter().all(|c| seen.insert(c.id));
        // Guard `max_id + 1 == u64::MAX` too: a next_id of u64::MAX would be
        // assigned by the next copy and then overflow on the following `+= 1`.
        let next_id = if unique && max_id < u64::MAX - 1 {
            max_id + 1
        } else {
            for (i, c) in items.iter_mut().enumerate() {
                c.id = i as u64 + 1;
            }
            items.len() as u64 + 1
        };
        let pinned = items.iter().filter(|c| c.pinned).count();
        ClipStore {
            items,
            next_id,
            dirty: false,
            undo: VecDeque::new(),
            version: 0,
            pinned,
        }
    }

    /// Monotonic mutation counter (see the field doc).
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Writes the history to disk atomically (see [`crate::state::write_atomic`]).
    pub fn save(&mut self) {
        let out = ClipsOut { clips: &self.items };
        if let (Some(file), Ok(json)) = (clips_file(), serde_json::to_string(&out)) {
            if crate::state::write_atomic(&file, &json) { self.dirty = false; }
        }
    }

    pub fn save_if_dirty(&mut self) {
        if self.dirty {
            self.save();
        }
    }

    /// Records a plain copy event (no rich formats). Returns `true` when it was
    /// accepted (new clip or an existing one bumped to the top) so the pet can
    /// react. Thin wrapper over [`ClipStore::add_copy_rich`].
    pub fn add_copy(&mut self, text: String, source: Option<String>) -> bool {
        self.add_copy_rich(text, source, None)
    }

    /// Records a copy event, optionally carrying the original rich formats
    /// (ADR-0014). Oversized or empty `formats` are dropped (the plain clip is
    /// still kept); on a duplicate bump, `formats` is refreshed like `source`.
    pub fn add_copy_rich(
        &mut self,
        text: String,
        source: Option<String>,
        formats: Option<RichFormats>,
    ) -> bool {
        self.add_content(text, source, formats, None, OnceCell::new())
    }

    pub fn add_image(&mut self, image: ClipImage, source: Option<String>) -> bool {
        let Some(image) = PreparedImage::from_image(image) else { return false };
        self.add_prepared_image(image, source)
    }

    pub(crate) fn add_prepared_image(&mut self, image: PreparedImage, source: Option<String>) -> bool {
        let (image, thumbnail) = image.into_parts();
        // Cache even a failed tiny-thumbnail allocation. Never retry a full
        // image decode on the UI thread for an already-prepared capture.
        self.add_content(String::new(), source, None, Some(image), OnceCell::from(thumbnail))
    }

    fn add_content(&mut self, text: String, source: Option<String>, formats: Option<RichFormats>, image: Option<ClipImage>, thumbnail: OnceCell<Option<tiny_skia::Pixmap>>) -> bool {
        if image.is_none() && (text.trim().is_empty() || text.len() > MAX_TEXT) {
            return false;
        }
        let existing = self.items.iter().position(|c| {
            if let Some(image) = &image { c.image.as_ref() == Some(image) }
            else { c.image.is_none() && c.text == text }
        });
        if let Some(image) = &image {
            let undo_bytes: usize = self.undo.iter().flatten().filter_map(|c| c.image.as_ref()).map(|i| i.png_b64.len()).sum();
            let used: usize = self.items.iter().enumerate()
                .filter(|(i, _)| Some(*i) != existing)
                .filter_map(|(_, c)| c.image.as_ref()).map(|i| i.png_b64.len()).sum();
            if used.saturating_add(undo_bytes).saturating_add(image.png_b64.len()) > MAX_STORED_IMAGES { return false; }
        }
        let formats = formats.filter(|f| !f.is_empty() && f.byte_len() <= MAX_RICH);
        let ts = now_ts();
        if let Some(i) = existing {
            // same text copied again: bump to top, refresh meta
            let mut clip = self.items.remove(i);
            clip.ts = ts;
            clip.image_generation = self.version + 1;
            clip.source = source.or(clip.source);
            clip.formats = formats.or(clip.formats);
            if let Some(thumbnail) = thumbnail.into_inner() { let _ = clip.thumbnail.set(thumbnail); }
            self.items.insert(0, clip);
        } else {
            let clip = Clip {
                id: self.next_id,
                text,
                source,
                pinned: false,
                ts,
                formats,
                tags: Vec::new(),
                image,
                ocr_text: None,
                image_generation: self.version + 1,
                thumbnail,
                flat: OnceCell::new(),
            };
            self.next_id += 1;
            self.items.insert(0, clip);
            self.evict();
        }
        self.touch();
        true
    }

    /// Attach local recognition to the same retained image without altering copy formats.
    pub fn set_ocr_text(&mut self, id: u64, generation: u64, image: &ClipImage, text: String) -> bool {
        if text.trim().is_empty() || text.len() > MAX_OCR_TEXT { return false; }
        let Some(clip) = self.items.iter_mut().find(|c| c.id == id && c.image_generation == generation && c.image.as_ref() == Some(image)) else { return false };
        clip.ocr_text = Some(text);
        self.touch();
        true
    }

    fn evict(&mut self) {
        let unpinned: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.pinned)
            .map(|(i, _)| i)
            .collect();
        let excess = unpinned.len().saturating_sub(MAX_HISTORY);
        // Remove oldest (highest indices in newest-first order) first so indices stay valid.
        for &i in unpinned.iter().rev().take(excess) {
            self.items.remove(i);
        }
    }

    pub fn get(&self, id: u64) -> Option<&Clip> {
        self.items.iter().find(|c| c.id == id)
    }

    /// Toggles a pin; refuses to pin beyond [`MAX_PINNED`].
    pub fn toggle_pin(&mut self, id: u64) -> Option<bool> {
        let c = self.items.iter_mut().find(|c| c.id == id)?;
        if !c.pinned && self.pinned >= MAX_PINNED { return None; }
        c.pinned = !c.pinned;
        let pinned = c.pinned;
        if pinned {
            self.pinned += 1;
        } else {
            self.pinned -= 1;
            // This can evict the very row being unpinned.
            self.evict();
        }
        self.touch();
        Some(pinned)
    }

    pub fn set_tags(&mut self, id: u64, input: &str) -> bool {
        let Some(tags) = parse_tags(input) else { return false; };
        let Some(clip) = self.items.iter_mut().find(|c| c.id == id) else { return false; };
        if clip.tags != tags { clip.tags = tags; self.touch(); }
        true
    }

    pub fn delete(&mut self, id: u64) -> bool {
        let Some(i) = self.items.iter().position(|c| c.id == id) else {
            return false;
        };
        let clip = self.items.remove(i);
        if clip.pinned {
            self.pinned -= 1;
        }
        self.push_undo(vec![clip]);
        self.touch();
        true
    }

    /// Removes all unpinned clips; returns how many were removed.
    pub fn clear_unpinned(&mut self) -> usize {
        let (kept, removed): (Vec<Clip>, Vec<Clip>) =
            self.items.drain(..).partition(|c| c.pinned);
        self.items = kept;
        let n = removed.len();
        if n > 0 {
            self.push_undo(removed);
            self.touch();
        }
        n
    }

    /// Marks the store changed: needs saving, and cached views are stale.
    /// Permanently discard expired entries, including session-only undo copies.
    pub fn expire_before(&mut self, cutoff: u64) -> bool {
        let keep = |clip: &Clip| clip.pinned || clip.ts >= cutoff;
        let previous = self.items.len();
        self.items.retain(keep);
        let mut changed = self.items.len() != previous;
        for batch in &mut self.undo {
            let size = batch.len();
            batch.retain(keep);
            changed |= batch.len() != size;
        }
        self.undo.retain(|batch| !batch.is_empty());
        if changed { self.touch(); }
        changed
    }

    fn touch(&mut self) {
        self.dirty = true;
        self.version += 1;
    }

    fn push_undo(&mut self, batch: Vec<Clip>) {
        if self.undo.len() >= MAX_UNDO {
            self.undo.pop_front();
        }
        self.undo.push_back(batch);
    }

    /// Restores the most recent delete/clear operation. Returns the id of one
    /// restored clip (for the panel to re-select), or None if nothing to undo.
    pub fn undo_delete(&mut self) -> Option<u64> {
        let batch = self.undo.pop_back()?;
        let first = batch.first().map(|c| c.id);
        for mut clip in batch {
            clip.image_generation = self.version + 1;
            // re-insert at the ts-sorted spot (items are newest first)
            let i = self
                .items
                .iter()
                .position(|c| c.ts <= clip.ts)
                .unwrap_or(self.items.len());
            if clip.pinned {
                self.pinned += 1;
            }
            self.items.insert(i, clip);
        }
        self.evict();
        self.touch();
        first
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn pinned_count(&self) -> usize {
        self.pinned
    }

    /// Clips for the panel: pinned first (newest first), then history
    /// (newest first), filtered by a case-insensitive substring query on
    /// text, source app and tags. A `#tag` token matches a whole tag only.
    pub fn visible(&self, query: &str) -> Vec<&Clip> {
        self.visible_filtered(query, None)
    }

    /// Like [`ClipStore::visible`], additionally restricted to clips whose
    /// source app equals `source` (case-insensitive), when given.
    pub fn visible_filtered(&self, query: &str, source: Option<&str>) -> Vec<&Clip> {
        self.filtered_indices(query, source)
            .into_iter()
            .map(|i| &self.items[i])
            .collect()
    }

    /// The row order behind [`ClipStore::visible_filtered`], as indices into
    /// the store. The panel caches this (keyed on [`ClipStore::version`])
    /// so the filter doesn't re-run over every clip text each frame.
    ///
    /// The query is split on whitespace into tokens; a clip is shown only when
    /// **every** token occurs in its text, source or tags (AND). Tokens starting
    /// with `#` require an exact tag match; all comparisons ignore case. Rows are
    /// ranked by relevance (prefix/word-start and earlier hits first, with a
    /// bonus when the whole query appears contiguously). Pinned clips always
    /// come first; ties keep newest-first.
    pub fn filtered_indices(&self, query: &str, source: Option<&str>) -> Vec<usize> {
        let q = query.trim();
        let tokens: Vec<&str> = q.split_whitespace().collect();

        // Source-filter gate + all-tokens-match gate, returning a relevance
        // score (higher is better) or `None` when the clip is filtered out.
        let score = |c: &Clip| -> Option<i64> {
            if let Some(want) = source {
                if !c.source.as_deref().is_some_and(|s| eq_ci(s, want)) {
                    return None;
                }
            }
            if tokens.is_empty() {
                return Some(0);
            }
            let mut total: i64 = 0;
            for tok in &tokens {
                // Ordinary tokens may land in any searchable field; #tokens
                // only match whole tags, including on image clips.
                let best = if let Some(tag) = tok.strip_prefix('#') {
                    c.tags.iter().any(|t| eq_ci(t, tag)).then_some(1000)
                } else {
                    match_score(&c.text, tok)
                        .max(c.ocr_text.as_deref().and_then(|s| match_score(s, tok)))
                        .max(c.source.as_deref().and_then(|s| match_score(s, tok)))
                        .max(c.tags.iter().filter_map(|tag| match_score(tag, tok)).max())
                };
                match best {
                    Some(s) => total += i64::from(s),
                    None => return None, // a token matched nowhere => hide the clip
                }
            }
            if tokens.len() > 1 && (contains_ci(&c.text, q) || c.ocr_text.as_deref().is_some_and(|s| contains_ci(s, q))) {
                total += PHRASE_BONUS;
            }
            Some(total)
        };

        // Ranked indices within one pin-group. `sort_by` is stable, so equal
        // scores preserve the store's newest-first order.
        let rank = |want_pinned: bool| -> Vec<usize> {
            let mut v: Vec<(usize, i64)> = self
                .items
                .iter()
                .enumerate()
                .filter(|(_, c)| c.pinned == want_pinned)
                .filter_map(|(i, c)| score(c).map(|s| (i, s)))
                .collect();
            v.sort_by(|a, b| b.1.cmp(&a.1));
            v.into_iter().map(|(i, _)| i).collect()
        };

        let mut out = rank(true);
        out.extend(rank(false));
        out
    }

    /// The clip at a [`ClipStore::filtered_indices`] position, if still valid.
    pub fn by_index(&self, i: usize) -> Option<&Clip> {
        self.items.get(i)
    }

    /// Distinct source apps across the history, most recently used first
    /// (case-insensitive dedupe, first spelling wins). Drives the panel's
    /// source-filter cycle button.
    pub fn sources(&self) -> Vec<&str> {
        let mut seen = std::collections::HashSet::new();
        let mut out: Vec<&str> = Vec::new();
        for c in &self.items {
            if let Some(s) = c.source.as_deref() {
                if seen.insert(s.to_lowercase()) {
                    out.push(s);
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_with(texts: &[&str]) -> ClipStore {
        let mut s = ClipStore::default();
        s.next_id = 1;
        for t in texts {
            s.add_copy(t.to_string(), None);
        }
        s
    }

    #[test]
    fn prepared_images_keep_canonical_identity_and_render_ready_thumbnail() {
        let mut pixels = tiny_skia::Pixmap::new(120, 90).unwrap();
        pixels.fill(tiny_skia::Color::from_rgba8(20, 50, 80, 255));
        let png = pixels.encode_png().unwrap();
        let expected = ClipImage::from_png(&png).unwrap();
        let mut store = ClipStore::default();
        assert!(store.add_prepared_image(PreparedImage::from_png(&png).unwrap(), Some("Synthetic".into())));
        let row = &store.items[0];
        assert_eq!(row.image.as_ref(), Some(&expected));
        let thumbnail = row.thumbnail.get().expect("thumbnail must be prepared before UI presentation").as_ref().unwrap();
        assert_eq!(thumbnail.data(), expected.thumbnail().unwrap().data());
        assert!(store.add_image(expected.clone(), None));
        assert_eq!(store.len(), 1, "prepared and public insertions share image identity");
        assert!(PreparedImage::from_png(b"invalid PNG").is_none());
    }

    #[test]
    fn expiration_prunes_inside_a_mixed_undo_batch() {
        let mut store = store_with(&["pin", "expired", "valid"]);
        let mut batch = std::mem::take(&mut store.items);
        for clip in &mut batch {
            clip.ts = if clip.text == "valid" { 10 } else { 9 };
            clip.pinned = clip.text == "pin";
        }
        store.push_undo(batch);
        store.expire_before(10);
        store.undo_delete().unwrap();
        assert_eq!(store.len(), 2);
        assert!(store.visible("pin")[0].pinned);
        assert!(store.visible("valid").len() == 1 && store.visible("expired").is_empty());
    }

    #[test]
    fn privacy_expiration_filters_live_and_undo_clips_and_keeps_pins() {
        let mut s = store_with(&["pin", "live old", "deleted old", "boundary"]);
        for c in &mut s.items {
            c.ts = if c.text == "boundary" { 10 } else { 9 };
        }
        let pin = s.visible("pin")[0].id;
        s.toggle_pin(pin);
        let deleted = s.visible("deleted old")[0].id;
        s.delete(deleted);
        assert!(s.expire_before(10));
        assert_eq!(s.len(), 2);
        assert!(s.get(pin).unwrap().pinned);
        assert!(s.undo_delete().is_none());
        assert!(!s.expire_before(10));
    }

    #[test]
    fn add_orders_newest_first() {
        let s = store_with(&["one", "two", "three"]);
        let v = s.visible("");
        assert_eq!(v[0].text, "three");
        assert_eq!(v[2].text, "one");
    }

    #[test]
    fn duplicate_copy_bumps_to_top() {
        let mut s = store_with(&["one", "two"]);
        assert!(s.add_copy("one".into(), Some("editor".into())));
        let v = s.visible("");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].text, "one");
        assert_eq!(v[0].source.as_deref(), Some("editor"));
    }

    #[test]
    fn rejects_empty_and_huge() {
        let mut s = ClipStore::default();
        assert!(!s.add_copy("   \n ".into(), None));
        assert!(!s.add_copy("x".repeat(MAX_TEXT + 1), None));
        assert!(s.is_empty());
    }

    #[test]
    fn eviction_spares_pinned() {
        let mut s = ClipStore::default();
        s.add_copy("keep me".into(), None);
        let id = s.visible("")[0].id;
        s.toggle_pin(id);
        for i in 0..(MAX_HISTORY + 20) {
            s.add_copy(format!("clip {i}"), None);
        }
        assert!(s.get(id).is_some(), "pinned clip evicted");
        assert_eq!(s.len(), MAX_HISTORY + 1);
    }

    #[test]
    fn pinned_sort_first_in_visible() {
        let mut s = store_with(&["a", "b", "c"]);
        let b_id = s.visible("").iter().find(|c| c.text == "b").unwrap().id;
        s.toggle_pin(b_id);
        let v = s.visible("");
        assert_eq!(v[0].text, "b");
        assert!(v[0].pinned);
    }

    #[test]
    fn search_filters_text_and_source() {
        let mut s = ClipStore::default();
        s.add_copy("Hello World".into(), Some("Chrome".into()));
        s.add_copy("안녕하세요".into(), Some("Code".into()));
        assert_eq!(s.visible("hello").len(), 1);
        assert_eq!(s.visible("안녕").len(), 1);
        assert_eq!(s.visible("chrome").len(), 1);
        assert_eq!(s.visible("zzz").len(), 0);
        assert_eq!(s.visible("").len(), 2);
    }

    #[test]
    fn search_multi_token_requires_all_tokens() {
        let mut s = ClipStore::default();
        s.add_copy("git clone https://example.com".into(), None);
        s.add_copy("git status".into(), None);
        // both tokens occur only in the first clip
        let v = s.visible("git clone");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].text, "git clone https://example.com");
        // a token that matches nothing hides everything
        assert_eq!(s.visible("git zzz").len(), 0);
    }

    #[test]
    fn search_tokens_span_text_and_source() {
        let mut s = ClipStore::default();
        s.add_copy("clone the repo".into(), Some("Terminal".into()));
        // "terminal" matches the source, "clone" matches the text
        assert_eq!(s.visible("terminal clone").len(), 1);
        assert_eq!(s.visible("terminal missing").len(), 0);
    }

    #[test]
    fn search_multi_token_korean() {
        let mut s = ClipStore::default();
        s.add_copy("안녕 세계".into(), None);
        s.add_copy("안녕하세요".into(), None);
        // "세계" only occurs in the first clip; "안녕" in both
        assert_eq!(s.visible("안녕 세계").len(), 1);
        assert_eq!(s.visible("안녕").len(), 2);
    }

    #[test]
    fn search_ranks_word_start_above_mid_word() {
        let mut s = ClipStore::default();
        s.add_copy("cat food".into(), None); // oldest: prefix match for "cat"
        s.add_copy("scattered notes".into(), None); // newest: mid-word "cat"
        let v = s.visible("cat");
        assert_eq!(v.len(), 2);
        // the prefix hit ranks first despite being older
        assert_eq!(v[0].text, "cat food");
    }

    #[test]
    fn search_ranks_phrase_above_scattered() {
        let mut s = ClipStore::default();
        s.add_copy("git clone the thing".into(), None); // contiguous phrase
        s.add_copy("clone it from git".into(), None); // newest: scattered tokens
        let v = s.visible("git clone");
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].text, "git clone the thing");
    }

    #[test]
    fn search_keeps_pinned_first_despite_score() {
        let mut s = ClipStore::default();
        s.add_copy("cat food".into(), None); // strong prefix match, unpinned
        s.add_copy("a scattered cat".into(), None); // weaker match, pinned
        let id = s
            .visible("")
            .iter()
            .find(|c| c.text == "a scattered cat")
            .unwrap()
            .id;
        s.toggle_pin(id);
        let v = s.visible("cat");
        assert_eq!(v.len(), 2);
        assert!(v[0].pinned);
        assert_eq!(v[0].text, "a scattered cat");
    }

    #[test]
    fn match_score_rewards_prefix_and_word_start() {
        let prefix = match_score("cat food", "cat").unwrap();
        let word = match_score("a cat", "cat").unwrap();
        let mid = match_score("scatter", "cat").unwrap();
        assert!(prefix > word && word > mid);
        assert_eq!(match_score("nope", "cat"), None);
        assert_eq!(match_score("anything", ""), Some(0));
    }

    #[test]
    fn source_filter_and_distinct_sources() {
        let mut s = ClipStore::default();
        s.add_copy("one".into(), Some("Chrome".into()));
        s.add_copy("two".into(), Some("Code".into()));
        s.add_copy("three".into(), Some("chrome".into())); // dup, different case
        s.add_copy("four".into(), None);
        // distinct, most recent first, first spelling kept per app
        assert_eq!(s.sources(), vec!["chrome", "Code"]);
        // filter is case-insensitive equality on the source
        let chrome = s.visible_filtered("", Some("CHROME"));
        assert_eq!(chrome.len(), 2);
        assert!(chrome.iter().all(|c| c.source.as_deref().unwrap().eq_ignore_ascii_case("chrome")));
        // sourceless clips only match without a filter
        assert_eq!(s.visible_filtered("four", Some("chrome")).len(), 0);
        assert_eq!(s.visible_filtered("four", None).len(), 1);
        // query and filter combine
        assert_eq!(s.visible_filtered("one", Some("chrome")).len(), 1);
        assert_eq!(s.visible_filtered("two", Some("chrome")).len(), 0);
    }

    #[test]
    fn delete_and_clear() {
        let mut s = store_with(&["a", "b", "c"]);
        let a_id = s.visible("").iter().find(|c| c.text == "a").unwrap().id;
        s.toggle_pin(a_id);
        let c_id = s.visible("").iter().find(|c| c.text == "c").unwrap().id;
        assert!(s.delete(c_id));
        assert_eq!(s.clear_unpinned(), 1); // "b"
        assert_eq!(s.len(), 1);
        assert!(s.get(a_id).is_some());
    }

    #[test]
    fn undo_restores_deletes_in_reverse_order() {
        let mut s = store_with(&["a", "b", "c"]);
        let b_id = s.visible("").iter().find(|c| c.text == "b").unwrap().id;
        let c_id = s.visible("").iter().find(|c| c.text == "c").unwrap().id;
        s.delete(b_id);
        s.delete(c_id);
        assert_eq!(s.len(), 1);
        // last deleted comes back first, at its old (newest-first) spot
        assert_eq!(s.undo_delete(), Some(c_id));
        assert_eq!(s.visible("")[0].text, "c");
        assert_eq!(s.undo_delete(), Some(b_id));
        assert_eq!(s.len(), 3);
        assert_eq!(s.undo_delete(), None, "nothing left to undo");
    }

    #[test]
    fn undo_restores_a_whole_clear() {
        let mut s = store_with(&["a", "b", "c"]);
        let a_id = s.visible("").iter().find(|c| c.text == "a").unwrap().id;
        s.toggle_pin(a_id);
        assert_eq!(s.clear_unpinned(), 2);
        assert_eq!(s.len(), 1);
        assert!(s.undo_delete().is_some());
        assert_eq!(s.len(), 3, "clear is undone as one operation");
    }

    #[test]
    fn search_is_case_insensitive_without_allocs() {
        assert!(contains_ci("Hello World", "WORLD"));
        assert!(contains_ci("HELLO", "hello"));
        assert!(contains_ci("안녕하세요", "녕하"));
        assert!(contains_ci("mixed 한글 Text", "한글 t"));
        assert!(!contains_ci("Hello", "World"));
        assert!(!contains_ci("", "x"));
        assert!(contains_ci("anything", ""));
    }

    #[test]
    fn preview_collapses_whitespace() {
        let c = Clip {
            id: 1,
            text: "\n\n  fn   main() {\n    body\n}".into(),
            source: None,
            pinned: false,
            ts: 0,
            formats: None,
            tags: Vec::new(),
            image: None,
            ocr_text: None,
            image_generation: 0,
            thumbnail: OnceCell::new(),
            flat: OnceCell::new(),
        };
        assert_eq!(c.preview(), "fn main() {");
        // flattened folds *every* line in (newlines -> single spaces), so the
        // row shows more than just the first line
        assert_eq!(c.flattened(), "fn main() { body }");
    }

    #[test]
    fn base64_round_trips_including_padding_and_binary() {
        for case in [
            &b""[..],
            &b"f"[..],
            &b"fo"[..],
            &b"foo"[..],
            &b"foob"[..],
            &b"fooba"[..],
            &b"foobar"[..],
            &[0u8, 1, 2, 253, 254, 255][..],
        ] {
            assert_eq!(b64_decode(&b64_encode(case)).as_deref(), Some(case));
        }
        // tolerant of whitespace, strict on junk
        assert_eq!(b64_decode("Zm9v\nYmFy"), Some(b"foobar".to_vec()));
        assert_eq!(b64_decode("not base64!"), None);
    }

    #[test]
    fn rich_formats_store_refresh_and_cap() {
        let mut s = ClipStore::default();
        let fmt = RichFormats { html: Some("<b>hi</b>".into()), rtf_b64: None };
        assert!(s.add_copy_rich("hi".into(), None, Some(fmt.clone())));
        assert_eq!(s.get(s.visible("")[0].id).unwrap().formats, Some(fmt));
        // a bumping plain copy keeps the existing formats; a new one refreshes
        let id = s.visible("")[0].id;
        assert!(s.add_copy("hi".into(), None));
        assert!(s.get(id).unwrap().formats.is_some(), "plain re-copy keeps formats");
        let fmt2 = RichFormats { html: None, rtf_b64: Some(b64_encode(b"{\\rtf1}")) };
        assert!(s.add_copy_rich("hi".into(), None, Some(fmt2.clone())));
        assert_eq!(s.get(id).unwrap().formats, Some(fmt2), "new formats refresh on bump");
        // oversized formats are dropped, the plain clip is still stored
        let huge = RichFormats { html: Some("x".repeat(MAX_RICH + 1)), rtf_b64: None };
        assert!(s.add_copy_rich("plain".into(), None, Some(huge)));
        assert!(s.get(s.visible("plain")[0].id).unwrap().formats.is_none());
    }

    #[test]
    fn formats_are_omitted_for_plain_clips_and_back_compat_loads() {
        // a plain clip serializes without a `formats` key (skip_serializing_if)
        let s = store_with(&["plain"]);
        let json = serde_json::to_string(&ClipsOut { clips: &s.items }).unwrap();
        assert!(!json.contains("formats"), "plain clips omit the key: {json}");
        // old clips.json with no `formats` field loads as None
        let legacy = r#"{"clips":[{"id":1,"text":"old","source":null,"pinned":false,"ts":0}]}"#;
        let back: ClipsFile = serde_json::from_str(legacy).unwrap();
        let s2 = ClipStore::from_items(back.clips);
        assert_eq!(s2.len(), 1);
        assert!(s2.get(1).unwrap().formats.is_none());
    }

    #[test]
    fn round_trips_through_json() {
        let mut s = store_with(&["alpha", "베타"]);
        let id = s.visible("")[0].id;
        s.toggle_pin(id);
        let json = serde_json::to_string(&ClipsOut { clips: &s.items }).unwrap();
        let back: ClipsFile = serde_json::from_str(&json).unwrap();
        let s2 = ClipStore::from_items(back.clips);
        assert_eq!(s2.len(), 2);
        assert_eq!(s2.pinned_count(), 1);
        assert!(s2.next_id > id);
    }

    #[test]
    fn preview_and_flattened_cap_on_chars_not_bytes() {
        // 60 Hangul chars = 180 UTF-8 bytes. A byte cap would truncate the
        // preview to ~40 chars; the char cap must keep all 60.
        let ko = "가".repeat(60);
        let mut s = ClipStore::default();
        s.next_id = 1;
        s.add_copy(ko, None);
        let c = &s.visible("")[0];
        assert_eq!(c.preview().chars().count(), 60);
        assert_eq!(c.flattened().chars().count(), 60);
    }

    #[test]
    fn corrupt_ids_are_renumbered_so_next_id_stays_free() {
        // A hand-edited clips.json with id == u64::MAX (and a duplicate) must
        // not panic/wrap or reuse an existing id: renumber and keep next_id
        // strictly above every clip so add_copy always mints a unique id.
        let legacy = format!(
            r#"{{"clips":[
                {{"id":{m},"text":"x","source":null,"pinned":false,"ts":0}},
                {{"id":5,"text":"y","source":null,"pinned":false,"ts":0}},
                {{"id":5,"text":"z","source":null,"pinned":false,"ts":0}}
            ]}}"#,
            m = u64::MAX
        );
        let back: ClipsFile = serde_json::from_str(&legacy).unwrap();
        let mut s = ClipStore::from_items(back.clips);
        let max = s.items.iter().map(|c| c.id).max().unwrap();
        assert!(s.next_id > max, "next_id must stay above every clip id");
        // a fresh copy gets a unique id — no panic, no collision
        assert!(s.add_copy("new".into(), None));
        let mut ids: Vec<u64> = s.items.iter().map(|c| c.id).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n, "clip ids must be unique after a corrupt load");
    }

    #[test]
    fn unique_max_minus_one_id_does_not_overflow_next_id() {
        // A *unique* clip at u64::MAX - 1 doesn't hit the duplicate-renumber
        // path, so the max_id guard must still renumber it: otherwise next_id
        // becomes u64::MAX and the following add's `next_id += 1` overflows.
        let legacy = format!(
            r#"{{"clips":[{{"id":{m},"text":"x","source":null,"pinned":false,"ts":0}}]}}"#,
            m = u64::MAX - 1
        );
        let back: ClipsFile = serde_json::from_str(&legacy).unwrap();
        let mut s = ClipStore::from_items(back.clips);
        assert!(s.next_id < u64::MAX, "next_id must leave room to increment");
        // two copies in a row must not panic (debug) or wrap to a colliding id
        assert!(s.add_copy("a".into(), None));
        assert!(s.add_copy("b".into(), None));
        let mut ids: Vec<u64> = s.items.iter().map(|c| c.id).collect();
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n, "ids stay unique across the u64 boundary");
    }
    #[test]
    fn tags_normalize_search_and_survive_copy_delete_undo_and_reload() {
        let mut s = store_with(&["invoice", "unrelated"]);
        let id = s.visible("invoice")[0].id;
        let version = s.version();
        assert!(s.set_tags(id, "#업무, Work, work, 참고"));
        assert!(s.version() > version);
        assert_eq!(s.get(id).unwrap().tags, ["업무", "Work", "참고"]);
        assert_eq!(s.visible("#WORK #업무 invoice").len(), 1);
        assert_eq!(s.visible("참고").len(), 1);
        assert!(s.visible("#wor").is_empty(), "#tag is an exact tag filter");
        assert!(s.visible("#invoice").is_empty(), "#tag never matches body text");
        assert!(s.add_copy("invoice".into(), None));
        assert_eq!(s.visible("#업무")[0].id, id);
        assert!(s.delete(id));
        assert!(s.visible("#업무").is_empty());
        assert_eq!(s.undo_delete(), Some(id));
        let json = serde_json::to_string(&ClipsOut { clips: &s.items }).unwrap();
        let loaded = ClipStore::from_items(serde_json::from_str::<ClipsFile>(&json).unwrap().clips);
        assert_eq!(loaded.visible("#업무")[0].tags, ["업무", "Work", "참고"]);
        assert!(s.set_tags(id, ""));
        assert!(s.get(id).unwrap().tags.is_empty());
    }

    #[test]
    fn invalid_tags_leave_existing_tags_intact() {
        let mut s = store_with(&["clip"]);
        let id = s.visible("")[0].id;
        assert!(s.set_tags(id, "keep"));
        assert!(!s.set_tags(id, &"가".repeat(MAX_TAG_CHARS+1)));
        assert!(!s.set_tags(id, "a b c d e f g h i"));
        assert_eq!(s.get(id).unwrap().tags, ["keep"]);
        assert!(!s.set_tags(u64::MAX, "tag"));
    }

    #[test]
    fn tag_search_combines_exact_and_partial_terms_with_source_filter() {
        let mut s = ClipStore::default();
        s.add_copy("분기 보고서".into(), Some("Code".into()));
        let report = s.visible("")[0].id;
        assert!(s.set_tags(report, "업무 Work 참고"));
        s.add_copy("#Work 업무 보고서".into(), Some("Chrome".into()));
        s.add_copy("다른 메모".into(), Some("Code".into()));
        let note = s.visible("")[0].id;
        assert!(s.set_tags(note, "Work"));

        for query in ["#wOrK #업무", "#업무 보고 CODE", "wor 참고", "  #업무\t#WORK  "] {
            let found = s.visible_filtered(query, Some("cOdE"));
            assert_eq!(found.len(), 1, "query: {query}");
            assert_eq!(found[0].id, report, "query: {query}");
        }
        assert_eq!(s.visible("wor").len(), 3, "ordinary terms search text and partial tags");
        assert_eq!(s.visible("#work").len(), 2, "body hashtags do not satisfy a tag filter");
        for query in ["#wor", "#업", "#Work #없는태그", "#업무 missing"] {
            assert!(s.visible(query).is_empty(), "query: {query}");
        }
        assert!(s.visible_filtered("#work #업무", Some("Chrome")).is_empty());
    }

    #[test]
    fn image_history_dedupes_separately_from_text_and_roundtrips() {
        let mut s = store_with(&["text"]);
        let mut pm = tiny_skia::Pixmap::new(3,2).unwrap();
        pm.fill(tiny_skia::Color::from_rgba8(5,20,80,255));
        let image = ClipImage::from_pixmap(&pm).unwrap();
        assert!(s.add_image(image.clone(), Some("Paint".into())));
        let id = s.visible("")[0].id;
        let generation = s.get(id).unwrap().image_generation;
        assert!(s.set_ocr_text(id, generation, &image, "Receipt 42 영수증".into()));
        assert!(s.set_tags(id, "사진"));
        s.toggle_pin(id);
        assert!(s.add_image(image.clone(), None));
        assert_eq!(s.len(), 2);
        assert_eq!(s.visible("#사진")[0].id, id);
        assert!(s.get(id).unwrap().pinned);
        assert!(s.get(id).unwrap().thumbnail().is_some());
        let json = serde_json::to_string(&ClipsOut { clips: &s.items }).unwrap();
        let loaded = ClipStore::from_items(serde_json::from_str::<ClipsFile>(&json).unwrap().clips);
        assert_eq!(loaded.get(id).unwrap().image.as_ref(), Some(&image));
        assert_eq!(loaded.visible("#사진").len(), 1);
        assert_eq!(loaded.visible("receipt 영수증")[0].id, id);
        assert_eq!(loaded.get(id).unwrap().text, "");
        assert!(!s.set_ocr_text(id + 1000, generation, &image, "late".into()));
        let old = r#"{"clips":[{"id":1,"text":"old","source":null,"pinned":false,"ts":0}]}"#;
        let old = ClipStore::from_items(serde_json::from_str::<ClipsFile>(old).unwrap().clips);
        assert!(old.get(1).unwrap().image.is_none());
        assert!(old.get(1).unwrap().tags.is_empty());
    }

    #[test]
    fn stale_ocr_cannot_cross_deletion_undo_or_expiration() {
        let mut store = store_with(&[]);
        let image = ClipImage::from_pixmap(&tiny_skia::Pixmap::new(2, 2).unwrap()).unwrap();
        store.add_image(image.clone(), None);
        let clip = &store.items[0];
        let (id, generation) = (clip.id, clip.image_generation);
        store.delete(id);
        assert!(!store.set_ocr_text(id, generation, &image, "deleted".into()));
        assert_eq!(store.undo_delete(), Some(id));
        assert!(!store.set_ocr_text(id, generation, &image, "restored".into()));
        let generation = store.items[0].image_generation;
        store.add_copy("unrelated".into(), None);
        let wrong = ClipImage::from_pixmap(&tiny_skia::Pixmap::new(3, 3).unwrap()).unwrap();
        assert!(!store.set_ocr_text(id, generation, &wrong, "wrong image".into()));
        assert!(!store.set_ocr_text(id, generation, &image, "  ".into()));
        assert!(!store.set_ocr_text(id, generation, &image, "a".repeat(MAX_OCR_TEXT + 1)));
        assert!(store.set_ocr_text(id, generation, &image, "retained".into()));
        store.expire_before(now_ts() + 1);
        assert!(!store.set_ocr_text(id, generation, &image, "expired".into()));
    }

    #[test]
    fn persisted_corrupt_image_is_skipped_without_losing_text_history() {
        let s = store_with(&["valid", "bad"]);
        let mut items = s.items;
        items[0].image = Some(ClipImage { width: u32::MAX, height: 100, png_b64: "invalid".into() });
        let loaded = ClipStore::from_items(items);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded.visible("")[0].text, "valid");
    }

    #[test]
    fn image_budget_includes_pinned_and_undo_payloads() {
        let mut s = store_with(&["budget"]);
        let id = s.visible("")[0].id;
        let image = ClipImage::from_pixmap(&tiny_skia::Pixmap::new(1,1).unwrap()).unwrap();
        // Simulate a full existing image store without allocating random pixels.
        s.items[0].image = Some(ClipImage { png_b64: "A".repeat(MAX_STORED_IMAGES), ..image.clone() });
        s.toggle_pin(id);
        assert!(!s.add_image(image.clone(), None));
        assert_eq!(s.len(), 1, "never evict a pinned item to admit an image");
        assert!(s.delete(id));
        assert!(!s.add_image(image, None), "undo payloads count toward the budget");
        assert_eq!(s.undo_delete(), Some(id));
    }

}
