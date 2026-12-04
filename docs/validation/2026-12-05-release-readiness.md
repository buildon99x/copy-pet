# Windows release-candidate acceptance — 2026-12-05

## Provenance

`codex/release-readiness` starts directly at `origin/main` **4d89bf9** and
transfers all clipboard-workflows and companion UX changes. Stronger actual
click/focus tests from **6788c36** are retained. The original work is recoverable
at `refs/backup/companion-ux-20261205` (**bcee9ea**). The old branch and main
were preserved. This is stabilization, not a public release.

All GUI tests used separate synthetic profiles in
`target/validation/release-readiness`. User history/settings were not replaced.
Computer Use uses the existing window-discovery opt-in, changing the test
window's shell style; desktop integration tests also exercise shipping tool
windows without that flag.

## Corrections

- Failed portable replay/combine retains its original ticket and shortcut;
  retry cannot silently paste the next row. F7 retains target guidance.
- Modified/repeated local commands cannot change retention or source exclusion.
- History/privacy mutations publish the generation at the action boundary,
  rather than silently discarding a fresh copy at the next watcher poll.
- Source restoration preserves the old restriction for its current generation,
  including restoration before the first poll and repeated policy changes.
- The native tray queue restores a hidden companion's previous visible level.
- Portable respects logical numpad navigation without treating Num Lock digits
  as arrows.

Failing regression evidence: `red-hidden.log`, `red-portable.log`,
`red-cutover.log`, `red-source.log`, `red-numpad.log`. Exact content, focus,
format and latency assertions remain. The release-policy race fixture now
pushes a genuinely different competing commit; an identical remote commit is
an idempotent push, not a stale-lease rejection.

## Verification matrix

| Area | Evidence and boundary |
| --- | --- |
| History, deduplication, capacity, pins, tags, search, delete/undo, clear, legacy JSON | Full unit tests and 31 public-Pet E2E flows; actual search/tag/pin interactions |
| Rich/plain text and images | Core E2E, Windows clipboard contracts and shipping-app two-editor queue test; HTML/RTF presence and removal asserted |
| Flyout and embedded panel | Both used through Computer Use; geometry/focus regressions and real restored-editor tests |
| Queue order, progress, replay, combine, limits and invalidation | Core E2E; native/portable external Notepad output |
| Real output failure/retry | Portable clipboard lock left the document unchanged; after release Beta replayed and Alpha remained pending |
| Registration conflict/recovery | Real competing Win32 registration plus policy tests; actual F7 rebind retained target guidance |
| Pause, exclusions, retention, late results | Core/worker/source-policy and clipboard boundary tests; privacy settings were not changed through Computer Use |
| Native OCR | Installed English and Korean recognizers, empty/invalid worker, actual F8/F9/F10, selected-copy suppression and live expiry |
| Twelve cats and motion | Catalog/cache/motion tests and bilingual previews; actual browse/cancel/apply/petting/drag/restart |
| Windows/menu/settings | Native menu reachability, hidden-tray queue desktop test, core geometry/scale/language/lock/window-level coverage |
| Store | Store-feature library tests; no installation/submission |
| Updates/autostart | Policy/menu/unit coverage; no live installation or registry changes |

Local results: **Native 267**, **Windows portable 260**, **Store library 228**,
**Python 16** tests passed. Native = 228 library + 31 public-core E2E + 2 OCR +
6 actual-desktop tests. Child-isolation reruns are not additional tests. Both
release Clippy runs are warning-free.

```powershell
$env:CLIPCAT_TEST_DESKTOP='1'
cargo test --locked --release --no-fail-fast -- --test-threads=1 --nocapture
cargo test --locked --release --features portable --target-dir target/portable -- --test-threads=1
cargo test --locked --release --features store --lib -- --test-threads=1
cargo clippy --locked --release
cargo clippy --locked --release --features portable --target-dir target/portable
python -m unittest discover -s tests -p 'test_*.py'
bash scripts/release.sh verify
cargo run --locked --release --example preview -- target/validation/release-readiness/previews
cargo run --locked --release --example workflow_bench -- target/validation/release-readiness/bench-profile
```

## Performance

Release builds on this Windows machine. CPU uses **one core** as 100%.

| Scenario | Observation |
| --- | --- |
| Native idle, 15.86 s | CPU 0.10%; working set 30.19→30.16 MiB; handles 139→139 |
| Portable idle, 10.50 s | CPU 0.30%; working set 45.70→45.71 MiB; private bytes unchanged; handles 235→236 |
| Native interaction, 39.43 s | CPU 0.484 s; working set 51.76→47.06 MiB; private bytes 25.49→21.46 MiB; handles 251→250 |
| 2048×1536 capture, 2 s heartbeat | Zero missed 100 ms replies; final sample max 6.06 ms, 156.25 ms process CPU |
| 60 distinct copies at 20/s | All 60 retained; final max UI reply 1.49 ms under unchanged 100 ms deadline |
| Large-image DIB output preparation | 111.16 ms wall / 125 ms CPU in isolated workflow benchmark |
| First thumbnail after validated insertion | 0.01 ms; decoded pixels reused |

FIFO reservations remain bounded to eight captures / 192 MiB through delivery;
decoder scratch is separate and image-limited. Gallery thumbnails and reduced
preview remain 331,776 B and 864,000 B, not total process memory.

No hang was observed in measured scenarios. Large-image **output** remains
synchronous; another owner's delayed Windows rendering can still block OS
access. Capture heartbeat results do not prove all output/autosave latency.
Long-duration soak and low-end-hardware measurements remain separate gates.

## Artifacts and limitations

Raw logs, performance JSON/CSV, profiles and screenshots are under ignored
`target/validation/release-readiness`. `actual-*` are real app captures;
`previews/` contains renderer output. Screenshots remain local because a
transparent cat can include desktop content.

macOS/Linux runtime results belong to the new branch's CI, not this Windows
run. Painted controls still expose only a window to UI Automation; screen-reader
support is incomplete. Mixed DPI, high contrast, touch/motor accessibility,
independent novice usability and long-term preference were
not established locally. No claim of universal accessibility, all-app shortcut
compatibility, zero latency or public-release completion is made.

Production/tag promotion and Store submission remain separate operations under
`docs/releasing.md`.
