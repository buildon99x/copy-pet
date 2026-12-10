# App capture management and companion hover controls

**Goal:** Implement the user-approved management screen and contextual source
action, and replace permanent companion labels with hover icon controls.

**Spec:** `docs/specs/app-capture-management.md`.
**Architecture:** Shared bounded model/renderer and existing source privacy policy;
one asynchronous platform catalog worker; shared semantic tree and backend glue.
**Tech stack:** Existing Rust, tiny-skia, AccessKit, Win32/AppKit/X11 APIs.

## Constraints and review focus

- Existing excluded-source keys and clipboard formats remain compatible.
- No first-copy prerequisite, window text collection, global input hooks, periodic
  app discovery, runtime network additions or new icon/artwork dependencies.
- Preserve source restoration cutovers, async output revocation, UI responsiveness,
  panel/cat geometry, hotkey registration and keyboard/AT access.
- Hidden hover icons do not steal clicks or pet the cat; reveal during explicit
  keyboard/assistive focus and clear on focus loss. No idle repaint loop.
- Source identities, Undo and async results are revalidated against current state.

## Tasks

- [x] Observe a failing empty-history management-entry regression.
- [x] Implement bounded manager, preference compatibility, policy/Undo integration,
  rendering and local keyboard navigation with core tests.
- [x] Add clipboard entry/context action, complete accessible manager/editor/scroll
  semantics, and implement hover-only companion icon painting/hit testing.
- [x] Implement bounded on-demand OS discovery and wire Native/Portable menus,
  lifecycle, activation and result polling; add real provider/catalog fixtures.
- [x] Run release Native/Portable checks and existing E2E, inspect preview PNGs,
  directly use both builds and fix observed UX problems.
- [x] Fresh whole-diff review and product docs/changelog update.

Delivery: commit/push the current branch, check all matching-head CI through
draft PR #95, run the final Windows build and report evidence/limits. The
versioned validation report records local results; PR checks record CI outcomes.
