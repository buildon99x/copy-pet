# Shortcut and queue UX reliability

> **For agentic workers:** Use superpowers:executing-plans to execute this plan inline.

**Goal:** Verify native shortcut conflicts and improve the existing queue/OCR command UX without changing saved bindings.
**Architecture:** Keep RegisterHotKey and its existing fallback policy. Guard local function-key commands at each backend input boundary. Derive queue status from pending/completed snapshots, keeping failures and inactive bindings distinct.
**Tech stack:** Rust, Win32, existing portable backend and bilingual renderer.
**Spec:** User request 2026-12-01; clipboard-workflows.md and AGENTS.md.

## Constraints and review focus
- Preserve default/configured chords, ordinary Ctrl+C/V and output focus restoration.
- No input hooks, new dependencies or automatic takeover of another app's shortcut.
- Alt+F4 and native Shift+F10 must not become queue/OCR actions.
- Reject autorepeat for F2–F10 commands while keeping repeated navigation/editing.
- Empty/completed queues must not advertise an active global shortcut.
- Report OS registration conflicts separately from app-local shortcut interception.

## Tasks
- [x] Add red regressions for modified/repeated local function keys; apply shared acceptance rule to native and portable paths.
- [x] Verify Win32 competing-holder refusal/release/recovery, registration-policy unit tests, and actual native fallback/total-failure/menu recovery.
- [x] Add queue progress regression; show pending/total, completed rows, inactive/failure states and actionable bilingual labels.
- [x] Review real native and Windows Portable UI with external synthetic editors using Computer Use; Chrome Ctrl+C/V also verified before the browser helper stopped that earlier turn.
- [x] Run native/portable release suites, Clippy and bilingual previews; document evidence, review and limits.

## Completion evidence — 2026-12-01

- Native final release suite: 256 tests (219 library + 31 e2e + 2 OCR + 4 opted-in actual desktop tests), zero failures. Portable: 246 tests (215 library + 31 e2e), zero failures.
- Native Clippy clean; Portable Clippy succeeds with the pre-existing `win_privacy.rs` type-complexity warning. Both preview generators and release verification exit zero.
- Actual native and Portable modifier, conflict, rebind, staged/direct paste and completed-state flows verified. Native embedded paste off/on, OCR F8/F9/F10 and Shift+F10 format preservation verified.
- Actual Portable use found stale Target feedback after output. Its regression failed before the fix; successful output now clears Target/Failed feedback. Actual staged output and completed replay passed after rebuilding; the waiting footer names the chord.
- Review found no important remaining defect. Existing configured/default chords were preserved: OS registration failure differs from an application-local chord being intercepted by a registered global shortcut.
- Original four session queue entries were discarded with explicit user approval. Latest native executable restored with the original `target/validation/qa-20261201` profile, settings/history retained, empty queue confirmed.
- Evidence: `target/validation/shortcut-ux/REPORT.txt`, logs, native/portable actual screenshots, and separately identified render previews. No actual macOS/Linux run; no Windows-key UI injection; held-F3 repeat bit checked by the native integration test.

## Rapid-copy follow-up

- Existing animation policy already retains only one latest pending reaction while completing the current motion. Retained this behavior instead of restarting motion or dropping clipboard history. Added a 12-cat continuous-burst regression across animation boundaries: no progress/badge reset, all 61 accepted distinct clips retained, latest source represented, at most one additional tail, drain within 2.64 simulated seconds.
- A final desktop rerun exposed unreliable context-menu test setup: it posted a middle-click notification and checked only the style flag before sending keys. The harness now uses actual input at verified owned pixels and requires foreground/active/focus readiness. Exact output, empty old target and final focus assertions are unchanged; deadlines remain 10 seconds. Ten consecutive focused runs and the subsequent whole suite passed.
- Actual 10-second bursts published 277 native and 278 Portable synthetic copies. Both panels responded and copy motion settled without a per-copy replay backlog. Native retained the latest 100 entries; Portable's existing polling sampled 26, including the last item (a capture limitation distinct from animation coalescing).
- During the burst measurement window, CPU was 2.59%/5.41% of one core (native/Portable), peak working sets 41.20/51.13 MiB; all sampled Responding flags true. These short release-build observations do not replace broader workload benchmarks.
- Final logs: `final-all-native.log`, `final-all-portable.log`, `final-all-clippy-*.log`, `menu-repeat-1.log` through `menu-repeat-10.log`, `continuous-burst-core.log`, `burst-summary.json` under the evidence directory. Latest native restored with original settings/history.
