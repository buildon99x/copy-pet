# LNR-0011: Real clipboard contention and extended navigation in desktop tests

- Date: 2026-11-30 · Area: Windows validation

## Symptom and causes

The native format round-trip test occasionally failed at its fixture's single
OpenClipboard assertion. Another OS consumer held the clipboard. The product
listener already retried from its timer, but raw DIB/privacy fixture writes did
not. Serialize the fixture's clipboard writes and retry acquisition for at most
one second. Keep all payload, ownership, generation and suppression assertions.
A second thread holding the real clipboard for 80 ms reproduces this failure.

The OCR preview test's Shift+Right selection collapsed instead of selecting the
exact requested range. Receiving EDIT diagnostics showed synthetic Shift state
transitions for nonextended keypad navigation. Waiting between keys alone did
not fix it. On this keyboard layout MapVirtualKeyW returned scan code 0x4d for
Right without the E0 prefix. Emit physical scan codes and explicitly mark
navigation keys with KEYEVENTF_EXTENDEDKEY. Acknowledge caret and exact selection
at each phase and release Shift on unwinding. Do not force EM_SETSEL, broaden the
expected range, skip menu Copy/Ctrl+C, or remove the external positive control.

## Takeaway

SendInput acceptance is not evidence that the receiving control interpreted a
key as intended. Observe that control's actual range and trace only synthetic
fixture input when diagnosing it. A clipboard lock failure is not permission to
skip the write or its contents checks.

A further shared-desktop failure showed SetWindowPos returning success while
WS_EX_TOPMOST stayed clear and an unrelated foreground window covered the
fixture's click point. A diagnostic run also recorded a successful promotion;
the return code alone did not establish the requested state. Create the fixture frames with
WS_EX_TOPMOST instead of relying on a later background promotion. Assert that
band before the physical click and retain exact hit-testing, mouse-up, foreground
and focused-EDIT acknowledgements. Never minimize unrelated user windows to make
these tests pass. Windows documents foreground permission for raising a window:
https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-setwindowpos

The separate unit-test editor also assumed SetForegroundWindow succeeded. Its
own GetFocus reported the EDIT while GetForegroundWindow stayed on another
application. Activate that test-owned, unobscured EDIT with physical mouse
movement/down/up and retain the original stable foreground/focus assertions.
Demote only the fixture after activation. This exercises the actual paste target
instead of making a background SetFocus look like a usable foreground editor.

## Xvfb function-key levels (2026-12-05)

The release-candidate X11 scenario showed an empty queue before any paste:
`xdotool key --clearmodifiers F3/F2` emitted Alt with the requested function
key. A private winit fixture reproduced physical F3, logical F3, repeat=false,
modifiers=ALT. The app correctly rejected these modified commands.

Keep that guard. `scripts/x11_test_key.py` chooses only the keymap's base-level
function keys, checks that command modifiers are clear, and sends balanced
XTest press/release events. The same fixture then creates both snapshots and
opens the queue; real X11 next/replay/combine and held-chord tests pass. No
shipping input diagnostics or global listeners are introduced. Assertions
still verify exact target content and queue behavior.

Windows Git's CRLF checkout also broke the Unix release-script fixtures under
WSL while Git Bash accepted them. `*.sh text eol=lf` keeps one runnable script
for both environments; the original three release tests remain unchanged.

## Shared-desktop EDIT acknowledgements (2026-12-06)

A sustained output fixture verified the exact child-owned clipboard generation,
then received an empty EDIT after one WM_PASTE. Metadata captured at the failure
identified a different process holding the clipboard, with the output owner and
sequence unchanged. A controlled owned reader reproduced empty paste while
locked and exact paste after release. The control EDIT must match the actual
multiline receiver: a zero-width single-line EDIT can truncate text and is not a
valid negative control.

Keep exact output and destination assertions. Replay only into a proven empty
owned EDIT, after validating the same owner, sequence and synthetic payload
under the clipboard lock. Bound retries to eight attempts and one second; log
every empty attempt and busy acquisition. Nonempty mismatch or a changed
generation fails immediately. Never terminate an unrelated locker or inspect
its clipboard contents. Preserve the first failure atomically so cleanup or a
watchdog panic cannot replace the original cause.

A clipboard-owner fixture must pump its own messages while waiting: an output
write can synchronously notify its old owner. SMTO_BLOCK on the initiating sent
message caused a fixture deadlock even though sent WM_NULL probes still replied.

## X11 focus-state key synchronization (2026-12-06)

Linux CI showed `LLinux synthetic`, no matching history rows, and an empty queue
before any paste shortcut. A real IME-enabled PortableApp fixture isolated one
`is_synthetic=true` KeyL press carrying `L`, with zero ordinary L presses in the
focus prelude. It inserted `L`; unchanged typing then produced `LLinux synthetic`.
No IME commit occurred. winit's focus-state events describe already-held keys;
they must not trigger app text or commands. Gate both portable keyboard surfaces
on nonsynthetic presses while retaining platform/AT preprocessing, modifier
updates and IME commits.

PointerRoot targets the window under the cursor. The controlled fixture must
move to and verify empty private-root space before holding keys, then balance
releases on every exit. Otherwise a legitimate initial L contaminates the
reproduction. Keep exact empty-prefix/search and queue assertions; do not change
the ordinary driver, add random delays or retry input to hide the failure.
