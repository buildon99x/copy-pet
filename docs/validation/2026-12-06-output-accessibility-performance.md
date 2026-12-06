# Image output, accessibility and sustained performance validation

Date: 2026-12-06 (Asia/Seoul)
Branch: `codex/release-readiness`, based on `main`; no production promotion.
Status: functional E2E, direct interaction, normal three-minute preflight and constrained five-minute preflight passed on the optimized candidate. The first constrained endurance attempt failed its latency gates and was stopped after 49.7 minutes. It is not a passing two-hour result. A fresh uninterrupted two-hour run awaits the user's availability for an extended exclusive-PC period.

## Changes under test

- Native Windows image output prepares PNG/DIB on a bounded worker (one active and one replaceable pending image). The UI validates the original clip identity, clipboard sequence, retention, queue ticket, destination and deadline before committing. Cancellation does not acknowledge a queue item.
- Image paste focus restoration advances through ticks rather than blocking the UI. Disabled, changed or expired destinations cancel output. An originally absent destination retains copy-only behavior.
- Shared AccessKit semantics expose the companion, gallery, history, search, tags, queue and explicit actions. UIA row selection does not copy. Stable identities and bounded request queues reject stale or hidden controls. Unicode selection/editing, repeat-safe activation, pointer focus and Ctrl+F6 navigation preserve ordinary shortcuts.
- Accessibility updates skip unchanged animation frames; focus geometry has a separate cache. The locked Windows adapter exposes writable scroll positions as named vertical sliders because its scrollbar role is read-only.
- Gallery reopening retains one movable, Pet-owned bundle of twelve compact thumbnails and one compact preview (1,195,776 pixel bytes). It resets selection, preview mode and interaction state on reopening; mismatched preview kinds decode one atlas. Detailed cat atlases are not cached globally.
- A synthetic release-mode Windows harness measures exact clipboard output, an owned EDIT paste acknowledgement, restart output, message latency and process resource trends. Private window-station creation was denied by this host; interactive mode was explicitly authorized for exclusive screen and clipboard use. No OS security setting was changed.

## Verification record

Evidence is local under `target/validation/final-hardening/`. Profiles and desktop captures remain local; they are not CI uploads.

| Check | Observed result on the frozen Windows source |
| --- | --- |
| Native Windows release suite | 321 unique tests passed: library 276, core E2E 31, actual UIA 5, OCR 2, native desktop workflows 7 |
| Windows Portable release | 305 passed across library 271, E2E 31 and actual UIA 3 |
| Store feature library | 276 passed |
| Windows acceptance harness | 13 pure tests and one actual clipboard-lock negative/positive control passed |
| Native scoped Clippy | Product, actual UIA/OCR suites, Windows soak and gallery benchmark passed with `-D warnings`; default Native and Portable checks also passed |
| Python tooling | 18 passed; release-policy verification passed |
| Cross-platform CI with gallery optimization | Head `71a39a96`, [run 47644366214](https://github.com/buildon99x/copy-pet/actions/runs/47644366214): Windows, macOS, Linux, release policy and changelog passed; release publication skipped |

Counts exclude nested child-process helper summaries. Cross-platform CI at the final commit is recorded below when available.

The source CI run above checks the PR merge result for head `71a39a96`. Linux passed 270 ordinary library tests plus five separate actual-X11 tests, 31 E2E and three release tests. Its production input fixtures and real app verified focus synchronization, exact search, target paste, queue order/replay/combine, no-target retention and held-chord single consumption. macOS passed 276 library, 31 E2E and three release tests, built x86_64/arm64 universal output, and actually ran arm64 startup, three synthetic captures, rich/plain paste and keypad reopening. The macOS test package is ad-hoc signed, not Developer ID signed or notarized. Windows passed Native, actual UIA/clipboard workflows, Korean OCR, Portable and update-worker execution. These are CI runtime checks, separate from Windows Computer Use and NVDA observations.

Actual Windows Computer Use covered Korean/English panels, gallery, keyboard focus, Unicode search, tag editing, queue actions and preserved history. Final direct use found ordinary search Ctrl+A did not select the query without control-navigation mode. After fixing it, both final binaries passed direct select-all/highlight/Backspace checks with both history rows preserved. A provider regression physically opens the search before any AT Focus/Invoke and also verifies ordinary tag select-all survives transfer to AT editing. NVDA 2026.3.2 Portable Speech Viewer was rerun against the frozen native binary and exposed real English search and Korean list, tag and copy-button announcements. Speech output text was inspected; synthesized audio quality was not evaluated. The current OneCore voice reports English as unsupported; label interoperability does not establish multilingual audio quality.

The gallery-optimized Native and Portable candidates were each used through Computer Use: select another cat, change numeric preview mode, cancel, reopen and verify the persisted cat and idle mode. Both then passed ordinary Korean search Ctrl+A/highlight/Backspace with both rows preserved. NVDA Korean/English announcements were repeated on the optimized Native executable. Captures `actual-cache-*.jpg/.txt` remain local.

Preview PNGs for Korean/English panels, companion, fish feedback and icon were inspected separately from actual running screenshots. Some emoji render as a fallback square with the available system fonts; Unicode search and editing still preserve those characters.

## Performance observations

These are measured short-run results, not substitutes for the sustained acceptance run.

- Optimized native 2048 × 1536 image output: canonical PNG bytes and DIB dimensions matched; new copy cancelled pending output; self-copy suppression held. Maximum UI reply 16.9326 ms with zero missed 100 ms replies (`native-gallery-cache-perf/large-image-output.json`). The optimized normal smoke additionally decoded the output DIB and compared its actual image pixels.
- Failed image focus handoff on the optimized native candidate: queued keyboard input acknowledged in 24.6809 ms; clipboard unchanged (`native-gallery-cache-uia/image-focus-input-ack.json`). This supplements sent-message heartbeats, which can miss queued-input starvation.
- Earlier candidate companion idle before AT activation: 15.245 s, 15.625 ms CPU = 0.1025% of one logical CPU; private memory about 20.74 MiB, working set about 32.91 MiB, 172 handles.
- Earlier pre-gallery native candidate open history/search with NVDA: 15.046 s, 140.625 ms CPU = 0.9346% of one logical CPU. Private memory 24,158,208 bytes, working set 44,154,880 bytes, 263 handles and eight threads were identical at both endpoints (`native-frozen-idle-nvda.json`).

Optimized native SHA-256: `CF017566F0575C8C6DFC8D5EAA890C78423150163089CC4A71926F0B1D2B53AA` (13,106,176 bytes). Optimized Portable SHA-256: `DC5757A7B089F5B15EE06BD61AAC88D5AE7FC23D4CA79E49DFCE473EBFF023A0` (13,122,560 bytes). The executables are retained under `candidate-*-gallery-cache/`. Harness SHA-256: `68B23BE430F2B18D8FCE8F3EBFE91363F9541F99EA0D4899FAE280C547B7E8E4`.

AccessKit integration added 72 locked package/version entries relative to its preceding commit; the complete branch adds 78 relative to its `origin/main` baseline. These include platform-specific dependencies and do not imply all packages run on Windows. Current standalone executable sizes are given above; no baseline binary-size delta is claimed. Gallery reuse retains 1,195,776 compact pixel bytes after first use, with one bundle moved between open and closed states.

Headless release profiling on CPU mask `1`, BelowNormal, isolated the gallery cost: before optimization median construction was 75.9242 ms, twelve thumbnail decodes/scales 66.1454 ms and compact preview 9.9113 ms. After optimization, the actual repeated next-cat/preview/cancel/reopen pattern took median 10.1521 ms, p95 11.5174 ms, maximum 11.6659 ms (30 samples); matching-kind warm reopen median was 0.0002 ms. The first lazy open remained 75.4416 ms. An uncached constructor control had a 218.0607 ms wall-time outlier with 93.75 ms process CPU; its off-CPU cause is not established. These are core timings without OS presentation or cold-disk guarantees; they are not the sustained acceptance result. Raw before/after JSON and English/Korean 1x/2x gallery PNGs were retained and inspected.

## Sustained acceptance

Optimized-candidate normal preflight passed (`smoke-normal-gallery-cache`): 180.389 seconds, 78 cycles, 16,385 heartbeats, zero missed 100 ms replies, maximum reply 76.1016 ms and maximum mutating dispatch 82.026 ms. Exact restart output passed. Resource medians changed by +2,056,192 private bytes, −1 handle, zero GDI objects and −3 threads. No EDIT retry or secondary-read busy acquisition was required.

Optimized-candidate constrained preflight passed (`smoke-constrained-gallery-cache`): 300.358 seconds, 125 cycles (12 image, 37 rich, 76 text), 26,368 heartbeats, zero missed 100 ms replies, maximum reply 74.3881 ms and maximum mutating dispatch 79.958 ms. Restart output matched exactly. Resource median changes were +380,928 private bytes, zero handles/GDI objects and −2 threads. Sampled peak private memory was 91.72 MiB and working set 108.39 MiB; sampled workload CPU averaged 5.20% of one logical CPU. One empty owned EDIT paste recovered against the same verified generation and remains logged. Maximum capture-to-commit time was 528.26 ms and asynchronous output completion 298.35 ms; these completion times are distinct from UI dispatch. The actual app affinity was `1`, priority BelowNormal, job process memory 536,870,912 bytes, with observer process mask `65534`. Both process launches verified these constraints. A five-minute result does not establish two-hour stability.

After these preflights the apps exited and screen/clipboard exclusivity was released at approximately 20:40 KST. The fresh 7200-second run with 600-second warm-up is not started; extending exclusivity beyond the earlier 20:53 estimate requires the user's availability reply. Previous partial run time will not count toward it.

Historical pre-optimization normal preflight passed: 180.345 seconds, 77 capture/output cycles, 16,304 heartbeats, zero missed 100 ms replies, maximum reply 77.9259 ms and maximum mutating dispatch 80.288 ms. Exact restart output passed. Resource medians changed by −106,496 private bytes, −1 handle, zero GDI objects and −3 threads. No EDIT retry or secondary-read busy acquisition was required in this run.

That pre-optimization native binary (`92677C14…`) started its requested 7200-second run at 18:53:29 KST on one logical CPU, below-normal priority and a 512 MiB process memory limit, with a 600-second warm-up. The actual child affinity mask was independently observed as `1` and priority as `BelowNormal`. This simulates resource constraints; it does not validate physical low-end hardware. The workload repeats text/rich capture and output, a 2048 × 1536 deterministic RGB-noise image every tenth cycle, embedded/flyout/gallery transitions and idle phases. Assistive technology and physical input are tested separately; the soak uses owned native message receivers.

At cycle 1180, about 2840 seconds into the run, gallery-opening `WM_LBUTTONDOWN` took 132.3017 ms and a heartbeat reached 113.4112 ms. Both exceed the unchanged 100 ms acceptance gates. The run was stopped at 2982.317 seconds: 1238 cycles, 261,096 heartbeats, one slow heartbeat and one slow mutating dispatch, exact restart output. Resource medians remained within gates (417,792 private-byte growth, zero handle/GDI/thread growth), but that does not make the overall run pass. Two empty EDIT attempts recovered against the same exact output generation and remain recorded.

The audit preserves the failed run and its first-miss correlation. Across 247 gallery openings the median was 72.91 ms, p95 80.79 ms, p99 87.39 ms and maximum 132.30 ms. Existing measurements cannot separate the outlier's app CPU work from scheduling delay. The validation process previously shared available CPUs with the target. The diagnostic harness now reserves the same target CPU across restart, moves all observer/driver threads onto the remaining CPUs, verifies actual masks/priority/job memory limit, and records slow-probe timing, command context and thread CPU evidence. Thresholds and workload are unchanged. The measured gallery optimization above reduces repeated decode work; its full desktop endurance result is pending.

The harness fails on any missed 100 ms heartbeat, any mutating message dispatch over 100 ms, incorrect output, failed restart acknowledgement or unbounded post-warm-up resource trend. Asynchronous image completion is measured separately from UI dispatch time. Resource gates compare median windows: private memory growth ≤32 MiB, handles/GDI growth ≤8, thread growth ≤2, with at least 120 post-warm-up samples.

Preflight investigation preserved separately: the first fixture blocked clipboard-owner notifications with `SMTO_BLOCK`; pumping the fixture's own messages fixed the deadlock. A subsequent one-shot EDIT acknowledgement failed at cycle 14 despite exact child-owned output; ownership errors during cleanup overwrote the first failure. Diagnostic changes preserve the first failure. A new run reproduced an empty EDIT at cycle 61 while another process held the clipboard; owner and output sequence stayed unchanged. A controlled owned-reader test reproduced empty paste under the lock and exact paste after release. The receiver now retries only an empty destination against the same locked, exact owned generation, with eight-attempt/one-second limits and every failed attempt logged. Nonempty mismatch and changed output still fail immediately. All latency and resource gates remain unchanged. Final sustained acceptance remains pending.

## Remaining scope limits

- Actual screen-reader validation is Windows NVDA/UIA. macOS VoiceOver and Linux Orca interaction are not established by compilation or CI.
- Native legacy text-paste restoration still has a bounded synchronous wait. A foreign clipboard owner with delayed rendering or a hung OS clipboard path can still delay an OS call; these changes do not guarantee immunity from every desktop freeze.
- Fresh two-hour statistics remain pending extended exclusive-PC availability. Short-run resource gates and earlier partial duration do not establish long-run acceptance.
- Rust 1.100 Linux Clippy reports seven existing style warnings; Rust 1.94 scoped Windows product checks are warning-free. Existing all-target utility/test lint findings were not suppressed.

Independent review of `71a39a96` found no P1/P2 code findings. Evidence-attribution corrections distinguish historical and optimized candidates, PNG byte/DIB dimension checks from the soak's actual DIB-pixel check, and wall-time outliers from unproven scheduling causes.
