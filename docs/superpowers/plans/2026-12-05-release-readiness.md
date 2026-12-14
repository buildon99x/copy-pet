# Main-based release readiness implementation plan

> **For agentic workers:** Use superpowers:executing-plans; preserve the current checkout and review the complete migration independently.

**Goal:** Preserve all clipboard-workflows and companion UX work on a new branch based directly on current main, then verify existing and new behavior to release-candidate standards.

**Architecture:** Keep the shared Rust Pet/ClipStore contracts and native Win32 / portable backends. Transfer the complete source delta, retain the stronger real-click desktop tests from the old branch, and fix only demonstrated defects with regression coverage.

**Tech Stack:** Rust stable/MSVC, Win32, winit/softbuffer, existing Cargo and Python test suites, Computer Use.

**Spec:** User request dated 2026-12-05; AGENTS.md; docs/specs/clipboard-workflows.md; docs/specs/companion-ux.md.

## Global constraints

- Existing user history/settings are preserved; use isolated synthetic profiles and content.
- No input hooks, activity telemetry, new network services, heavy dependencies or weakened assertions.
- Use locked release builds for tests and performance measurements.
- A release candidate is not a public release: no production promotion, tagging or update installation.
- Native Windows and Windows portable are actual local targets; do not claim macOS/Linux execution without their CI evidence.

## Review focus

1. Clipboard contention, large payloads and rapid changes must not stall the UI or bypass privacy.
2. Ordered paste must preserve target identity, exact content/order and retry position after failure.
3. Delete, expiry, pause and exclusion must revoke snapshots and late worker results.
4. Gallery/search/queue transitions, modified/held shortcuts and window geometry must remain consistent.
5. Persistence must remain compatible with existing profiles; idle and repeated operations must have bounded CPU/memory behavior.

## Task 1: Preserve and migrate

- [x] Inspect status, latest remote refs, old-branch follow-up and merge base.
- [x] Save original uncommitted source as recoverable commit/ref.
- [x] Create codex/release-readiness at origin/main (4d89bf9); apply full cumulative delta.
- [x] Retain old-branch strengthened real-click/focus assertions; unset main upstream.
- [x] Compare final migration against backup and old branch; record provenance.

## Task 2: Regression and release checks

- [x] Run complete native release tests with CLIPCAT_TEST_DESKTOP=1; all desktop scenarios must execute.
- [x] Run complete Windows portable release tests and Clippy for both backends.
- [x] Run Python asset/release-policy checks, release.sh verify, applicable example tests and bilingual render previews.
- [x] Investigate each failure before fixing; reproduce defects in a failing regression test, apply minimal fix, rerun affected and full tests.

## Task 3: Actual E2E and performance

- [x] Use Computer Use on the built app: companion/gallery/apply/cancel/petting/drag, clipboard open/search/tag/pin, queue ordering/output/replay/combine/conflicts, rich/plain and image/OCR flows, persistence and native menu reachability.
- [x] Repeat relevant flows on Windows portable; explicitly distinguish native-only features.
- [x] Measure release idle, continuous copies, repeated gallery/panel work and large image capture. Preserve raw CPU/working-set/UI-response evidence, report sample duration and limits.
- [x] Gate demonstrated native large-image UI response at existing 100 ms deadline (zero missed replies); no deliberately weaker performance or functional assertions.

## Task 4: Independent review and delivery

- [x] Have a read-only reviewer inspect the cumulative main delta and five review-focus areas.
- [x] Fix substantive findings with RED/GREEN regressions and full-suite verification.
- [x] Record an E2E feature matrix with pass/fail/unverified, exact commands, measurements, screenshots and remaining release blockers.
- [x] Commit verified source on the new branch and leave a reproducible native build for testing. Do not delete the old branch or publish a release.
