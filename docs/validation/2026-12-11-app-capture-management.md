# App capture management and hover controls — 2026-12-11

Branch: `codex/release-readiness`. Baseline:
`2f6b721c7e471a8c6afc4c4dd0fe9a8e56f41771`.

## Scope and regression evidence

The owner approved a searchable running-app picker, explicit per-app capture
controls, a discoverable settings entry and history source action with Undo.
The companion's permanent text controls were replaced by icons revealed by local
hover or explicit keyboard/assistive focus.

The initial empty-history management-entry regression failed at runtime before
implementation: `app_capture_management_is_discoverable_before_any_copy` could
not find the management title/action. Evidence:
`target/app-capture-management-red.log`.

Code review additionally identified a Windows alpha gap that could hide hover
controls before the pointer reached them, stale opposite-direction accessibility
actions, repeated Enter changing policies, native OCR shortcuts bypassing the
manager modal, and repeated per-character search-paste filtering. All were fixed
and retained as regressions.

Additional runtime-red evidence is preserved as `stale-action-red.log`,
`modal-geometry-red.log`, `modal-anchor-red.log` and `modal-drag-red.log` under
the validation directory. Old direction/source action requests and temporary
modal persistence each failed their intended assertion before the relevant fix.
The subsequent Native library and core E2E runs passed these regressions.

The first actual provider run exposed an invalid fixture assumption: root-window
SetFocus does not deliver an AccessKit Focus action on this adapter. Assistive
entry now uses the visible Pet button. The ordinary pointer fixture instead
uses an opaque-pixel hover and physical icon click, preserving its independent
input coverage. A real latent visibility flag from panel/gallery AT focus was
fixed in both backends; the physical hover regression then passed. App capture
is observed live before the 30-second autosave and compared against the exact
durable history after normal exit.

The real UIA consumer also rejected InvokePattern for the manager action when
it incorrectly carried the current policy's `toggled` state. Explicit action
buttons now expose Invoke, while the parent row describes the actual state;
the provider's Invoke assertion was retained. Computer Use found Portable's
first Escape swallowed by semantic navigation. `portable/escape-red.log`
reproduced it in the provider before the fix, and `escape-green.log` passed the
same single-press Back/Close assertions afterward.

## Verification status

Final release Native and Portable builds, Clippy with `-D warnings`, and complete
serialized Windows suites passed. No thresholds, privacy assertions, output
identity checks or ordinary pointer-input checks were relaxed.

| Windows build | Library | Core E2E | Actual UIA | OCR | Desktop | Total |
|---|---:|---:|---:|---:|---:|---:|
| Native | 289 | 37 | 9 | 2 | 7 | 344 |
| Portable | 283 | 37 | 5 | — | — | 325 |

The normally ignored own-process catalog test was also explicitly run on
Windows and passed (one additional Native check). Its equivalent remains
ignored in the Portable default suite. The 23 Python tests passed under
Ubuntu-24.04 WSL; `scripts/release.sh verify` passed. Independent source review
found no remaining P1/P2 issue after the fixes. Linux Xvfb and macOS production
catalog probes are connected to their existing hosted smoke workflows; current
matching-commit CI results are tracked in [draft PR #95](https://github.com/buildon99x/copy-pet/pull/95/checks).

Final short performance samples, with no compiler running:

- 2048×1536 image output: max UI reply **17.5319 ms**, zero missed 100 ms replies;
  exact PNG/DIB, cancellation after a new copy, and self-copy suppression passed.
- Image capture: max UI reply **6.2503 ms**, zero missed replies; **156.25 ms**
  process CPU during a two-second observation. This is a short sample, not an
  idle or low-end hardware CPU guarantee.
- 60 synthetic copies at 50 ms intervals: all 60 retained; max UI reply
  **1.7334 ms**.

Computer Use directly operated Native Korean and Portable English shipping
binaries in separate synthetic profiles: idle/hover icons, physical cat-icon
entry, gallery browsing/petting preview/cancel, keyboard Ctrl+F6/Tab/Enter entry,
history-to-management entry, Korean/English search, select-all/clear, running-app
picker/Refresh/Back, Portable E entry, single Escape closure and normal exit.
Actual UIA separately exercised adding an external app before its first copy,
capture on/off, Undo, held Enter, exact durable history, modal OCR blocking and
crossing the native transparent hover gap. Both Computer Use profiles retained
two history rows, Ragdoll, two managed app names and one original exclusion.

Local logs, screenshots and synthetic evidence are under
`target/validation/app-capture-20261211/`. Important actual screenshots are
`cua-native-ko-manager.png`, `cua-portable-en-manager.png` and
`cua-portable-en-escape.png`; `preview/` contains separately identified renderer
previews of KO/EN management, picker, idle and hover controls.

A final first-use check found the gesture caption overpainting the icon-name
tooltip. `tooltip-red.log` records the failing pixel comparison. The caption
now yields only while an icon's tooltip is present, without changing onboarding
state. KO/EN checks cover both icons; Computer Use inspected the new Native KO
and Portable EN first-use profiles, verified the names and guidance restoration
after leaving the icon, and exited normally. Both profiles retained zero clips
and `onboarded=false`. Clean actual Portable screenshots are
`cua-first-portable-en-choose.png` and `cua-first-portable-en-clipboard.png`;
first-use renderer variants are separately named under `preview/`.

## CI-discovered validation repairs

The first hosted run at `33db998` passed Linux X11, both Windows library/core
suites, all new Windows UIA checks and Korean OCR. One pre-existing Native
context-menu test timed out waiting for its popup. Its first-hit pixel selector
could choose transient hover controls; the artifact did not record its actual
chosen coordinate, so that specific failure's pixel cannot be proven afterward.
The fixture now uses the unchanged closed-cat screen anchor, a body-first
candidate and a 3×3 owned neighborhood, revalidates after pointer placement, and
still sends one physical click. Popup ownership, foreground, the ten-second
deadline, editor A/B contents/focus, exact formats and plain-text stripping
remain strict. Three targeted replays and the full Native suite passed; new
timeout diagnostics include target/hit/rectangle/style/foreground.

macOS passed build, Clippy, tests, rendered assets and universal packaging, but
the smoke helper's hardcoded `target/release/deps` search missed the runner's
Cargo test-artifact layout. It now resolves the exact current library-test
executable through offline/locked Cargo JSON **before** launching the smoke GUI.
It never probes an app binary with `--list`. Missing metadata or missing fresh
catalog evidence fails closed. Five mocked regressions cover non-`deps` paths,
app/non-test rejection, missing executables, pre-GUI failure and stale results;
their failures were observed before the fixes. All 23 Python checks now also
run in the validation/release-policy CI gate. These repairs change validation
only; the separate first-use rendering fix is recorded above.

Frozen binaries:

- Native: 13,242,368 bytes; SHA-256
  `528458B3B758E74CA46DF88B08EE3B933940ACA7678914F388DCFE033231348E`.
- Portable: 13,258,240 bytes; SHA-256
  `765E3547DF43B14EDE594AE9A39E54AB34ADECC9BE8E66CBCD6E9D1B841A15EF`.

## Limits

Automated semantic/provider tests and a task-based Computer Use walkthrough do
not establish usability for all users. Fresh human participants, physical low-end
hardware, mixed-DPI/high-contrast configurations and a new continuous two-hour
soak are not part of this change's validation. Existing long-run limitations are
recorded separately in the prior performance report.
