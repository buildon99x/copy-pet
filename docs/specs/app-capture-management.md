# Discoverable per-app capture management

Date: 2026-12-11. User approved the interactive app-management proposal and
requested hover-only companion icon controls.

## Approved behavior

- Always expose **App copy capture / 앱별 복사 수집** through the shared/native
  menus and a small discoverable clipboard-panel entry.
- Management rows show app identity and an explicit **Collect / Don't collect**
  state. Changes apply immediately to future copies; existing history stays.
- **Add app** opens a searchable snapshot of running applications. Choosing an
  app adds it with capture off, without copying from that app first. Discovery
  runs only on Add/Refresh, on one bounded background worker; no startup polling.
- The history overflow offers the source app's explicit capture on/off action.
  Unknown-source rows cannot pretend to exclude an identifiable application.
- Offer one local Undo for a policy change. It must not overwrite a later,
  unrelated change. Keep legacy `excluded_sources` authoritative and compatible.
- Remember explicitly added app metadata so turning capture on does not make the
  row vanish on reopening. Bound metadata to 256 entries; when full, evict only
  enabled convenience metadata, never an excluded policy. Existing exclusion
  limit remains 128. Retain source key/name only, not paths or window titles.
- Companion text buttons become cat-face and clipboard icon controls, revealed
  on pointer hover. Keep local tooltips and keyboard/assistive focus access;
  idle companion is clean. Hidden controls must neither intercept clicks nor
  accept stale accessibility activation. No vibration or new sounds are added.
- On the Windows layered window, crossing the transparent gap between the cat
  and its icons retains an already revealed toolbar while the pointer remains
  inside that window's bounds. This temporary local hover bridge stops outside
  the window or when another surface opens; it does not alter alpha hit testing
  or install an input listener.

## Architecture and contracts

Common `app_manager.rs` owns `CaptureApp { source: String, name: String }`,
`Mode::{Manage,Picker}`, bounded UI state and painting. OS discovery stays in
`platform/app_catalog.rs` and returns `Result<Vec<CaptureApp>, ()>`.

Backend/core interface:

- `Pet::open_app_manager()`; `Pet::app_manager_open() -> bool`.
- `Pet::take_app_catalog_request() -> Option<u64>`.
- `Pet::receive_app_catalog(id: u64, result: Result<Vec<CaptureApp>, ()>)`.
- `Pet::set_app_capture(source: &str, enabled: bool)`; single existing privacy
  mutation path publishes action-time source/generation cutovers.
- `MenuAction::OpenAppManager`, `NavKey::AppManager`,
  `PanelAction::SetSourceCapture(u64, bool)` (current clip id, revalidated).
- Public `Pet::app_manager: Option<AppManager>` for semantics; model API and
  layout rectangles are coordinated between core and UI workers before use.
- `Pet::companion_controls_visible() -> bool` and
  `Pet::set_companion_keyboard_controls(bool)` preserve focus-driven visibility.

`AppCatalogWorker::request(id)` / `poll()` coalesce to one active and one latest
request. Results are instance-token validated; stale/closed surfaces discard them.
Windows enumerates visible app process identity, macOS running application
identity, X11 client WM_CLASS. Never read window titles/values or install input
hooks. Unsupported discovery has an explicit localized state; known/excluded
apps remain manageable. No new runtime network or heavy dependencies.

Preserve panel/cat position and restore previous geometry when management closes.
Escape returns from the picker to management or closes management in one press,
including when assistive/keyboard control navigation is active.
Monitor fitting of this modal does not overwrite the ordinary panel's saved
offsets. Saving or quitting while it is open stores the cat's screen anchor,
converting its logical origin through backing density at the portable boundary.
Flyout entry transfers to the companion management surface without accidental
paste. Opening settings retires pending paste focus handoffs. The retired paste
queue remains absent, including F2–F7 and Ctrl+Alt+J/K/L registrations.

## Verification

Prove no-history discovery/selection, case-insensitive legacy policy, explicit
on/off, Undo, bounds, stale catalogs/actions, modal ownership, Unicode app search,
keyboard/AT controls and hidden hover controls. Retain ordinary history/rich/plain/
image/OCR, privacy cutovers, suppression and paste target tests. Run release
Native/Portable build, Clippy and tests, inspect KO/EN previews and directly use
both Windows apps. Confirm matching-head Windows/macOS/Linux CI before reporting
cross-platform results. Physical haptics and a new endurance soak are out of scope.
