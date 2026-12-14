# Windows workflow reliability implementation plan

> **For agentic workers:** Use superpowers:executing-plans to implement task by task.

**Goal:** Restore the native paste setting, fix the two reproduced desktop test failures without relaxing assertions, and measure/improve release responsiveness.
**Architecture:** Keep native menus connected to the existing Pet setting. Separate test input dispatch from acknowledgment. Preserve clipboard payload/identity, capture privacy epochs, rich/image formats, and suppression when addressing measured UI blocking.
**Tech stack:** Existing Rust/Win32/tiny-skia; Windows release builds; Computer Use with isolated synthetic profiles.
**Spec:** User request of 2026-11-30; docs/specs/clipboard-workflows.md; AGENTS.md.

## Constraints and review focus
- Keep existing discovery-mode changes; no worktree, dependency changes, release, or push.
- Keep exact selected ranges, clipboard contents/ownership, image history and external positive-control assertions.
- Retry only busy clipboard acquisition with a deadline; never substitute success, skip tests, or force a selection with EM_SETSEL in desktop tests.
- Release synthetic modifiers on error; do not operate unrelated desktop windows.
- Profile release CPU and UI-response latency using synthetic text/images, including image bursts and OCR.
- Any background result must remain bounded and reject results invalidated by pause/exclusion/deletion.

## Task 1: Native menu
- [x] Extract native menu construction from display without changing existing items.
- [x] Add a native menu regression test that fails because Paste on select is missing.
- [x] Add the localized checked item, snapshot value and dispatch to Pet::toggle_paste_on_select.
- [x] Verify both checked states; manually toggle and paste via embedded panel and flyout.

## Task 2: Clipboard fixture contention
- [x] Add a deterministic competing-reader test reproducing single-attempt acquisition failure.
- [x] Use a bounded acquisition helper for fixture writes; preserve all subsequent payload/sequence checks.
- [x] Keep test-owned clipboard operations serialized and report the holder on timeout.
- [x] Run the original native round-trip test and new contention regression.

## Task 3: Preview input ordering
- [x] Reproduce copying_preview_selection_keeps_image_history_and_suppresses_copy_feedback unchanged.
- [x] Test the hypothesis that releasing Shift before the receiving EDIT has processed arrows collapses selection.
- [x] Acknowledge start/caret/range between physical input phases; release Shift with an unwind-safe guard.
- [x] Keep menu Copy, Ctrl+C, exact contents, unchanged image history, suppression and external positive control checks.

## Task 4: Responsiveness
- [x] Record baseline release image timings/CPU and capture heartbeat; measure live idle/image CPU and exercise panel/search, output and OCR.
- [x] Add a regression reproducing the measured blocking path before its fix.
- [x] Implement the smallest bounded fix supported by evidence; record before/after measurements.
- [x] Verify privacy, ordering, shutdown and resource bounds around any asynchronous work.

## Task 5: Final verification
- [x] Release build, native/portable Clippy and complete native/portable tests with --locked.
- [x] Repeat affected real GUI flows using Computer Use and save actual screenshots.
- [x] Review the diff; update changelog, specification and relevant LNR for user-visible fixes.
- [x] Report actual passes/failures, release performance evidence and limitations.

## Execution evidence
- Shift-release timing alone did not fix selection. Receiver tracing identified missing E0 navigation flags; exact ranges now pass with scan-code/extended-key input.
- Shared-desktop fixture activation also required initial topmost style and real mouse activation. Hit, foreground, focus and payload checks remain strict.
- Final native suite: 250/250. Portable: 241/241. Desktop suite: 4/4 (two consecutive complete passes after fixture correction, counting focused and full runs).
- 3MP capture heartbeat: 108.31 ms / 1 missed deadline before; 7.00 ms / 0 after. Details: target/validation/fixes/REPORT.txt.
- Computer Use repeated menu matrix, rich/image formats, Korean/English OCR, selection copy, search, queue paste and restart persistence; 20 actual screenshot files.
- Read-only code review found and resolved stale-generation and raw/output reservation issues. Final review found no important defects.
