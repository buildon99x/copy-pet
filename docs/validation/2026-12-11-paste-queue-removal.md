# Paste queue removal validation

Date: 2026-12-11 (Asia/Seoul). Branch: `codex/release-readiness`.
Request: remove the paste queue completely. Base: `a3f5ee5b1dfaac5318742ccb026594727e267519`.

## Result and scope

Removed the session queue model, snapshot/ticket APIs, queue preference, menus,
footer controls, row order badges, accessibility actions and translations. Native
Windows, Windows Portable, macOS and X11 no longer register a queue shortcut.
F2–F7 and Ctrl+Alt+J/K/L have no queue action. OCR F8–F10, Ctrl+F6 accessibility
navigation, the normal panel hotkey and quick-copy digits remain.

Old `queue_hotkey` settings are ignored and omitted on a normal save. Other
settings and clipboard history remain compatible. Internal capture/output/AT
channels and the bounded fish animation buffer remain. Ordinary image output
keeps exact row/generation, epoch, sequence, retention and destination checks;
partial-write suppression retains its previous nonqueued acknowledgement policy.

## Executed local checks

| Check | Result |
| --- | --- |
| Native release build and tests | 310 unique tests passed: 264 library, 32 core E2E, 5 actual UIA, 2 OCR, 7 native desktop workflows |
| Windows Portable release build and tests | 293 passed: 258 library, 32 E2E, 3 actual UIA |
| Native and Portable Clippy | Both passed with `--locked --release` and `-D warnings` |
| Python tooling | 18 passed in existing Ubuntu-24.04 WSL; Windows keymap tests also passed separately |
| Change policy and patch whitespace | `scripts/release.sh verify` and `git diff --check` passed |
| Rendering | Release preview generated; actual PNGs inspected for English/Korean history, cat gallery, fish, icon and text |

Counts exclude nested child helper summaries. Queue-only tests were deleted with
the feature; mixed tests retain ordinary history, rich/plain output, two-editor
focus restoration, image identity, privacy and suppression assertions. A new
regression was observed failing on legacy preference serialization before the
removal, then passing. Actual UIA checks assert no queue controls in either
language, unchanged history after F2–F7 and independent availability of all three
retired global chords. The native menu test rejects old command 56 in EN/KO.

The first desktop attempt was blocked by the previous running ClipCat singleton.
After that exact previous process was stopped, a converted plain-paste fixture
failed its HTML-absence assertion: it mixed a synthetic Control event with a
posted Enter message. The fixture now sends one ordered Ctrl+Enter input stream
after verifying foreground/focus, with modifier cleanup on unwind. Exact pasted
text and zero HTML/RTF assertions were preserved; all seven desktop tests then
passed. This fixture correction does not change the product's paste policy.

On the final Native candidate, 2048×1536 image output matched canonical PNG bytes
and DIB dimensions, cancelled after a new copy, and suppressed its own copy.
Maximum UI reply was 13.3153 ms with zero missed 100 ms replies. The failed-focus
posted keyboard acknowledgement was 1.5575 ms and clipboard contents stayed
unchanged. These are short E2E measurements, not sustained performance evidence.

## Direct Windows use

Computer Use directly operated both final executables with separate synthetic
profiles that initially included the legacy queue preference. Korean and English
history showed no queue controls; F2/F3 left history unchanged. Korean search,
Ctrl+A selection, Backspace, explicit copy and pinning worked. Both profiles
retained two history rows, the selected Birman and one newly pinned clip; the
obsolete preference disappeared after save. Production user history was not used
as fixture data. Actual screenshots and renderer previews are separate artifacts.

Local evidence: `target/validation/remove-queue-20261211/`, including build/test
logs, `actual-native-*.jpg/.txt`, `actual-portable-*.jpg/.txt`, UIA/OCR/performance
JSON and `previews/`. Desktop captures remain local and are not CI uploads.

Native SHA-256: `563BDBE5FC182992AC0AFA17502119746354AFE24778503C22E1CC1CCE47470F`.
Portable SHA-256: `9718A91E17CD02B16DCBF82DCF83B8720AA655359347FE603C4B875080DA6432`.
The frozen executables are in `candidate-native/` and `candidate-portable/` under
the evidence directory.

## Review and limits

A fresh read-only whole-diff review and an incremental fixture review found no
P1/P2 findings. Platform CI for this branch is recorded in the checks of
[PR #95](https://github.com/buildon99x/copy-pet/pull/95); use the matching source
revision when reading those results. Windows Computer Use is the direct desktop
evidence here. macOS and Linux runtime evidence comes from their CI flows;
VoiceOver/Orca, physical low-end hardware and a new uninterrupted two-hour soak
were not manually validated for this removal. Historical endurance reports are
preserved as historical results. No production promotion, tag or release was made.
