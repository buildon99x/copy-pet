# Remove paste queue implementation plan

**Goal:** Remove the paste queue completely, as requested, and keep ordinary clipboard capture, history, search, tags, pinning and rich/plain/image output intact.

**Design:** Delete the session-only queue model, queue settings, menu/footer/row actions, accessibility nodes and all dedicated shortcut registrations. Former F2–F7 queue actions and Ctrl+Alt+J/K/L bindings disappear; OCR F8–F10 and the normal panel hotkey remain. Ignore old `queue_hotkey` JSON fields through the existing unknown-field compatibility rule. Preserve internal event/worker queues and fish animation buffering.

**Approach:** Full removal is appropriate because the user requested removal of the feature. Hiding controls would leave reserved shortcuts and unused state. No replacement workflow is introduced.

**Architecture:** Keep ordinary `ClipPick` output and exact image identity/privacy validation, removing queue-only tickets and acknowledgements. Keep both Windows Native and Portable implementations aligned. Update current documentation and validation scripts; retain historical validation reports as historical evidence.

## Constraints and review focus

- Do not remove capture/output worker queues, AT action channels or fish feedback buffering.
- Preserve existing user history/settings, ignoring only the obsolete queue preference.
- Preserve flyout/embedded focus restoration, image cancellation and self-copy suppression.
- No hidden queue shortcut registration, footer controls, row badges or accessibility actions.
- Replace mixed queue/history E2E coverage with equivalent ordinary-history coverage; delete tests only when their sole behavior is the removed feature.

## Steps

- [x] Add and observe failing no-queue menu/settings regressions.
- [x] Remove core queue state/actions/settings and the queue module, updating core regressions.
- [x] Remove painted/accessibility/i18n entry points and update previews.
- [x] Remove platform queue shortcuts/output special cases; preserve ordinary output contracts and actual E2E.
- [x] Update current specs/README/changelog and CI smoke scenarios.
- [x] Run release Native/Portable build, Clippy and tests; inspect previews and directly use both apps with synthetic data.
- [x] Review the complete diff and report actual results and remaining limits.

Local evidence and limits: `docs/validation/2026-12-11-paste-queue-removal.md`.
