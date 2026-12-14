# Responsive accessible output implementation plan

> **For agentic workers:** Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task by task.

**Goal:** Remove image-output UI stalls, make the painted app operable with assistive technology, and verify sustained resource use.

**Architecture:** A bounded native worker prepares image bytes; the UI owns validation and clipboard commits. A shared semantic model feeds native and portable adapters; commands return through Pet's existing interaction paths.

**Tech Stack:** Rust, Win32, winit, AccessKit 0.25.2, Windows adapter 0.35.2, winit adapter 0.34.2.

**Spec:** `docs/specs/responsive-accessible-output.md`

## Global constraints

- Preserve clipboard suppression, focus restoration, retention, queue success acknowledgement and source exclusions.
- Use synthetic profiles and content; no new input hooks, telemetry or runtime network capability.
- Release builds for performance. Never substitute cross compilation for OS runtime evidence.

## Review focus

- A newer copy or destination change while conversion runs must cancel stale output.
- Queue snapshots survive ordinary history eviction but not privacy/retention invalidation.
- Filtered/deleted accessibility nodes cannot activate a different row.
- Korean/emoji editor selection must preserve Unicode boundaries.
- Sustained image churn and repeated panel/gallery use must not grow resources without bound.

## Task 1: Native image preparation

Files: `src/platform/win_output.rs`, `windows.rs`, `mod.rs`, `tests/windows_ocr_selection.rs`.

- [x] Prove preparation runs on caller in a failing worker regression; implement worker and bounded replacement tests.
- [x] Integrate asynchronous completion with epoch, sequence, snapshot and destination checks, plus localized preparing/cancellation/failure feedback.
- [x] Run worker regressions and actual large-image desktop heartbeat/output E2E; verify exact bytes and cancellation.

## Task 2: Shared semantics and platform adapters

Files: `src/accessibility.rs`, `accessibility_tests.rs`, `pet.rs`, `pet_tests.rs`, `i18n.rs`, `platform/win_accessibility.rs`, `windows.rs`, `portable.rs`, `Cargo.toml`, `Cargo.lock`.

- [x] Add failing tree/action tests for gallery/history/queue/editing and stale requests.
- [x] Implement stable bounded trees and route validated commands through Pet. Preserve two-stage clear and queue contracts.
- [x] Install adapters before windows become visible; queue cross-thread AT actions onto the UI thread.
- [x] Verify keyboard navigation, Unicode editing, real provider actions and actual screen reader behavior on Windows; run portable and OS CI checks. Latest native/portable direct use and NVDA Speech Viewer passed; all OS CI passed at `71a39a96`. VoiceOver/Orca and audio quality remain explicit limits.

## Task 3: Sustained and constrained validation

Files: `examples/windows_soak.rs`, `scripts/soak_windows.ps1`, validation report.

- [x] Build isolated synthetic workload with exact clipboard acknowledgements and process resource samples; fail if singleton is already in use. Private-station creation was denied on this host; the user explicitly authorized exclusive screen/clipboard use in interactive mode.
- [ ] Pass the normal preflight, then run the same final native candidate for two hours with one CPU and a 512 MiB process limit; check measured thresholds and restart persistence.
- [x] Re-run native/portable E2E and release checks. Independently review changes, fix findings and report measured results and remaining limits. Native 321, Portable 305, Store 276 and harness 14 passed, with Clippy/release-policy/all-OS CI. Fresh 180-second normal and 300-second constrained preflights passed; this does not complete the preceding two-hour task.

The first constrained attempt failed at 49.7 minutes and is preserved. Measured gallery decoding was reduced with a bounded compact asset bundle; observers now use different CPUs. The new uninterrupted 7200-second run awaits a reply on extending exclusive screen/clipboard availability beyond the original estimate. Local test apps have exited.
