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
