# Image output, accessibility and sustained performance validation

Date: 2026-12-06 (Asia/Seoul)
Branch: `codex/release-readiness`, based on `main`; no production promotion.
Status: final Windows E2E, direct interaction and normal preflight passed. The two-hour constrained run started at 18:53:29 KST and is still in progress.

## Changes under test

- Native Windows image output prepares PNG/DIB on a bounded worker (one active and one replaceable pending image). The UI validates the original clip identity, clipboard sequence, retention, queue ticket, destination and deadline before committing. Cancellation does not acknowledge a queue item.
- Image paste focus restoration advances through ticks rather than blocking the UI. Disabled, changed or expired destinations cancel output. An originally absent destination retains copy-only behavior.
- Shared AccessKit semantics expose the companion, gallery, history, search, tags, queue and explicit actions. UIA row selection does not copy. Stable identities and bounded request queues reject stale or hidden controls. Unicode selection/editing, repeat-safe activation, pointer focus and Ctrl+F6 navigation preserve ordinary shortcuts.
- Accessibility updates skip unchanged animation frames; focus geometry has a separate cache. The locked Windows adapter exposes writable scroll positions as named vertical sliders because its scrollbar role is read-only.
- A synthetic release-mode Windows harness measures exact clipboard output, an owned EDIT paste acknowledgement, restart output, message latency and process resource trends. Private window-station creation was denied by this host; interactive mode was explicitly authorized for exclusive screen and clipboard use. No OS security setting was changed.

## Verification record

Evidence is local under `target/validation/final-hardening/`. Profiles and desktop captures remain local; they are not CI uploads.

| Check | Observed result on the frozen Windows source |
| --- | --- |
| Native Windows release suite | 317 unique tests passed: library 272, core E2E 31, actual UIA 5, OCR 2, native desktop workflows 7 |
| Windows Portable release | 301 passed across library 267, E2E 31 and actual UIA 3 |
| Store feature library | 272 passed |
| Windows acceptance harness | 11 pure tests and one actual clipboard-lock negative/positive control passed |
| Native scoped Clippy | `--bin clipcat --test windows_accessibility --test windows_ocr_selection --example windows_soak -- -D warnings` passed |
| Python tooling | 18 passed; release-policy verification passed |
| Latest Linux compile/unit/X11 | 256 library + 4 X11 + 31 E2E + 3 release tests passed; workflow rerun pending |

Counts exclude nested child-process helper summaries. Cross-platform CI at the final commit is recorded below when available.

Actual Windows Computer Use covered Korean/English panels, gallery, keyboard focus, Unicode search, tag editing, queue actions and preserved history. Final direct use found ordinary search Ctrl+A did not select the query without control-navigation mode. After fixing it, both final binaries passed direct select-all/highlight/Backspace checks with both history rows preserved. A provider regression physically opens the search before any AT Focus/Invoke and also verifies ordinary tag select-all survives transfer to AT editing. NVDA 2026.3.2 Portable Speech Viewer was rerun against the frozen native binary and exposed real English search and Korean list, tag and copy-button announcements. Speech output text was inspected; synthesized audio quality was not evaluated. The current OneCore voice reports English as unsupported; label interoperability does not establish multilingual audio quality.

Preview PNGs for Korean/English panels, companion, fish feedback and icon were inspected separately from actual running screenshots. Some emoji render as a fallback square with the available system fonts; Unicode search and editing still preserve those characters.

## Performance observations

These are measured short-run results, not substitutes for the sustained acceptance run.

- Final native 2048 × 1536 image output: canonical PNG and DIB matched; new copy cancelled pending output; self-copy suppression held. Maximum UI reply 13.0379 ms with zero missed 100 ms replies (`native-frozen-perf/large-image-output.json`).
- Failed image focus handoff: queued keyboard input acknowledged in 10.5044 ms; clipboard unchanged (`native-uia-verified/image-focus-input-ack.json`). This supplements sent-message heartbeats, which can miss queued-input starvation.
- Earlier candidate companion idle before AT activation: 15.245 s, 15.625 ms CPU = 0.1025% of one logical CPU; private memory about 20.74 MiB, working set about 32.91 MiB, 172 handles.
- Frozen native open history/search with NVDA: 15.046 s, 140.625 ms CPU = 0.9346% of one logical CPU. Private memory 24,158,208 bytes, working set 44,154,880 bytes, 263 handles and eight threads were identical at both endpoints (`native-frozen-idle-nvda.json`).

Frozen native SHA-256: `92677C14DBCD1AB8FE2943AB304BC777E8CCF83E71FB33CC57CF72CA94D1602B` (13,105,152 bytes). Frozen Portable SHA-256: `FED86653C2B2CCEF701CE7847362459977BFA373BDF367AA6D7C2C594BCCEFAB` (13,121,536 bytes). Both standalone executables are retained under `candidate-*-20261206/` in the local evidence directory.

## Sustained acceptance

Normal preflight passed: 180.345 seconds, 77 capture/output cycles, 16,304 heartbeats, zero missed 100 ms replies, maximum reply 77.9259 ms and maximum mutating dispatch 80.288 ms. Exact restart output passed. Resource medians changed by −106,496 private bytes, −1 handle, zero GDI objects and −3 threads. No EDIT retry or secondary-read busy acquisition was required in this run.

The same frozen native binary started its 7200-second run at 18:53:29 KST on one logical CPU, below-normal priority and a 512 MiB process memory limit, with a 600-second warm-up. The actual child affinity mask was independently observed as `1` and priority as `BelowNormal`. This simulates resource constraints; it does not validate physical low-end hardware. The workload repeats text/rich capture and output, a 2048 × 1536 deterministic RGB-noise image every tenth cycle, embedded/flyout/gallery transitions and idle phases. Assistive technology and physical input are tested separately; the soak uses owned native message receivers.

The harness fails on any missed 100 ms heartbeat, any mutating message dispatch over 100 ms, incorrect output, failed restart acknowledgement or unbounded post-warm-up resource trend. Asynchronous image completion is measured separately from UI dispatch time. Resource gates compare median windows: private memory growth ≤32 MiB, handles/GDI growth ≤8, thread growth ≤2, with at least 120 post-warm-up samples.

Preflight investigation preserved separately: the first fixture blocked clipboard-owner notifications with `SMTO_BLOCK`; pumping the fixture's own messages fixed the deadlock. A subsequent one-shot EDIT acknowledgement failed at cycle 14 despite exact child-owned output; ownership errors during cleanup overwrote the first failure. Diagnostic changes preserve the first failure. A new run reproduced an empty EDIT at cycle 61 while another process held the clipboard; owner and output sequence stayed unchanged. A controlled owned-reader test reproduced empty paste under the lock and exact paste after release. The receiver now retries only an empty destination against the same locked, exact owned generation, with eight-attempt/one-second limits and every failed attempt logged. Nonempty mismatch and changed output still fail immediately. All latency and resource gates remain unchanged. Final sustained acceptance remains pending.

## Remaining scope limits

- Actual screen-reader validation is Windows NVDA/UIA. macOS VoiceOver and Linux Orca interaction are not established by compilation or CI.
- Native legacy text-paste restoration still has a bounded synchronous wait. A foreign clipboard owner with delayed rendering or a hung OS clipboard path can still delay an OS call; these changes do not guarantee immunity from every desktop freeze.
- New dependency/binary cost and the final candidate SHA, two-hour statistics, final CI links and portable package are recorded after acceptance.
- Rust 1.100 Linux Clippy reports seven existing style warnings; Rust 1.94 scoped Windows product checks are warning-free. Existing all-target utility/test lint findings were not suppressed.
