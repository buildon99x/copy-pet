# ADR-0027: Action-time clipboard generation cutovers

- Date: 2026-12-05
- Status: Accepted
- Extends ADR-0026 and clipboard-workflows.md.

## Problem

A watcher that resets its baseline at its next poll drops an allowed copy made
after deletion, clear, retention changes or pause/resume. Restoring an excluded
source before its first observation can also retroactively authorize the
source's still-current private clipboard generation.

## Decision

The platform supplies generation-only callbacks. A core CaptureBoundary mutex
publishes the revocation epoch together with the generation sampled at the
user action, without opening the clipboard or reading payloads. Windows native
rejects that cutover generation even if its OS notification arrives late.
Windows portable and macOS seed their watcher from that cutover, discard an
old pending read and accept a genuinely newer generation exactly once.

Portable source restoration associates the generation present at restoration
with its former SourceEpoch. Restrictions accumulate for repeated changes at
one generation; unrelated sources remain eligible. One current cutover plus
weak references to in-flight policies keeps bookkeeping bounded.

X11 does not expose an equivalent reliable generation counter. Keep its
conservative owner/text resynchronization and report that limitation. Windows
portable execution does not verify X11 or macOS behavior.

## Output retry

A staged portable replay/combine retains its ticket and shortcut after output
failure. Only success or revision/privacy invalidation retires it. UI pending
target state is independent of transient feedback, so rebinds do not advertise
an inactive completed queue while a replay awaits its destination.

## Verification

Regressions cover action-before-next-copy, unobserved private-generation
restoration, repeated same-generation policy changes, supersession, pause pairs,
replay/combine fail-retry with pending and completed queues, and F7 guidance.
Native desktop tests cover hidden-tray queue restoration and 60 copies at 20/s
under the existing 100 ms UI response deadline. These do not remove Windows
delayed-rendering waits or establish arbitrary payload/output latency bounds.
