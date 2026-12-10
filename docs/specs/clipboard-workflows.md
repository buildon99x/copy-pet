# Clipboard workflow improvements

Updated 2026-12-11. This specification covers capture privacy, clipboard history output and searchable image text.

## Intent and constraints

Keep the existing checkout, legacy JSON compatibility, rich formats, image identity,
copy suppression, focus restoration and the quiet cat. No input hooks, activity
statistics, network services, language-model downloads or bundled fonts. Windows
native is the primary product. English/Korean strings belong in i18n.rs.

## 1. Capture privacy

Provide an always-visible app-management entry with explicit capture switches,
searchable running-app selection without a first copy, and a history overflow
source action. Keep existing exclusions and a bounded set of explicitly chosen
app names across restarts. Discover identities only on Add/Refresh off-thread;
never read external window titles or values. Reject excluded copies before storing them
or triggering cat feedback. Match source names case-insensitively; identify this
as application-level exclusion, not website/password-field detection. Read the
source application's identity at the clipboard event, never titles or contents.
Honor confidential/transient clipboard markers on macOS and supported Windows
clipboard exclusion formats before reading payloads. Linux has no claimed marker
guarantee. Keep existing pause/resume synchronization.

Offer retention presets: unlimited (legacy default), 1, 7 and 30 days. Pinned
items are exempt. Apply expiration on load, setting change and periodically.
Expiration also invalidates pending image output and OCR results for the expired
clips and prevents undo from restoring them.
Expose capture/retention state through localized menus/panel feedback. Existing
stored content is not retroactively purged just by excluding a source; explain
the distinction. Exclusion affects ClipCat only, not OS/other apps' history.

Windows honors `ExcludeClipboardContentFromMonitorProcessing` and a zero
`CanIncludeInClipboardHistory` flag. macOS honors concealed, transient and
auto-generated pasteboard markers. macOS identifies the foreground application
when polling. A rapid app switch or background writer can produce a different
name. X11 uses the selection owner's WM_CLASS when available. Unknown sources
remain eligible. macOS and Windows use clipboard change numbers to acknowledge
a self-write. X11 uses the selection-owner window when the X server can verify
its process ID through XRes. Without that identity a self-write may appear as
a new copy. The portable shortcuts with the panel closed are `E` to open app
management and `R` to cycle retention. Seconds since the
last copy determine expiry; periodic cleanup runs once per minute.

## 2. Clipboard panel shortcut

OS registration conflicts differ from application-local shortcut interception.
Another registered global owner makes registration fail; a browser or editor's
local binding may instead be intercepted by a successfully registered global
shortcut. ClipCat cannot detect every application's local bindings. The panel
hotkey menu explicitly offers a change action and shows an unavailable state
when no preset was registered. Existing configured/default chords are preserved.

## 3. Image text

Windows native first: explicit per-image local OCR action, plus an opt-in setting
for new-image background indexing if reliable within the same bounded pipeline.
Once recognized, text is searched by the existing query engine, with the original
thumbnail retained and an explicit copy-text action/preview. OCR metadata must not
replace image identity, rich formats or original bytes. Keep old clips readable.
Use the installed Windows OCR capability; no cloud or model bundle. Bound image
size, work queue, duration and output; keep UI responsive, clean up resources,
show localized empty/error/unavailable results and allow retry. Late results for
removed/expired clips must be discarded. Supported installed OCR languages govern
recognition; Windows execution and Korean/English accuracy need actual OS proof.
Other platforms retain image behavior and must not advertise unavailable OCR.

The native Windows panel uses F8 for recognition/retry, F9 for preview and F10 for plain-text copy. These commands accept a single unmodified press. Navigation and text editing continue to support repeat. In the preview, Ctrl+C, Ctrl+Insert and the Copy menu copy the selected characters. Selection copies use the same plain-text writer and clipboard notification suppression as F10. Recognition is manual. One active job accepts at most a validated 16-megapixel image, times out after 20 seconds, and returns at most 64 KiB of UTF-8. The helper exchanges data through anonymous pipes. Pause, source-exclusion changes, deletion and expiration invalidate in-flight results. Recopying or restoring the same image also invalidates the previous request. Historical OCR remains subject to the same retention rules as the source image.

Microsoft documents package identity as a requirement for Windows.Media.Ocr. The Store build supplies package identity. Standalone availability depends on the host. A missing activation or profile-language engine produces the localized unavailable message. English and Korean recognition require corresponding installed Windows OCR support and a matching user-profile language. ClipCat does not install language packs.

## Alternatives and choices

Privacy uses source exclusion and storage limits rather than promising universal
password detection. OCR uses installed OS capabilities.

## Verification

Meaningful tests exercise synthetic confidential copies, expiration/undo,
ordinary history output, recognition search/persistence and late
results. Run release build, Clippy and complete existing tests for each feature.
Generate and inspect English/Korean previews for changed UI. Run the macOS app
in an isolated test profile, exercise reachable flows, capture screenshots, then
quit. Verify Windows native/portable compilation and CI when possible; never
equate cross-compilation with real Windows manual testing. Commit/push each unit
over the repository's SSH remote; do not release or promote production.


The native Windows desktop tests open synthetic editor and ClipCat windows and
write to the session clipboard. Hosted Windows CI runs them automatically. To
run them locally, use a dedicated interactive Windows session with no ClipCat
instance, set `CLIPCAT_TEST_DESKTOP=1`, then run `cargo test --locked --release`.
For Computer Use, set `CLIPCAT_TEST_WINDOW_DISCOVERY=1` and `CLIPCAT_CONFIG_DIR`
to an isolated test directory before launching the native executable. The cat and
flyout use `WS_EX_APPWINDOW` instead of `WS_EX_TOOLWINDOW` so window inventory
can discover them. This opt-in adds taskbar visibility without changing the
production activation, rendering, clipboard or paste logic. Ordinary launches
retain tool-window behavior. Use synthetic clipboard data in this session.
`CLIPCAT_TEST_DESKTOP` alone does not change window styles in automated tests.

Native Windows image capture copies bounded available PNG/DIBV5/DIB candidates
under the clipboard lock, then closes it before normalization, thumbnail creation
and source icon extraction. One FIFO worker prepares accepted text and image
captures in order. At most eight captures reserve 192 MiB in aggregate, including
raw formats and conservative allowances for canonical output, thumbnails and
metadata. Reservations precede large buffer copies and survive until delivery.
The single active decoder has additional bounded scratch memory under the
16-megapixel limit. Saturation retries the latest clipboard generation on a UI
tick; intermediate copies not yet accepted may be coalesced. A generation that
changed before acquisition is never marked observed. Accepted copies survive
later ordinary clipboard changes, but pause, source exclusion, explicit deletion,
clear and retention changes revoke late results. Ordinary quit drains accepted
work while continuing to pump window messages. Clipboard-owner delayed rendering
still happens inside the Windows clipboard read and can wait on that external
application; the worker does not promise a timeout for an unresponsive owner.

Both native context menus expose the existing localized, checked Paste on select
setting. It governs selection in the embedded panel. The hotkey flyout retains
its immediate-paste contract regardless of that setting.
The CI language fixture saves the input PNG, recognized text, selected system
fonts, installed recognizers and profile-language evidence for English and Korean.
