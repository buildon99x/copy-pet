# LNR-0013: Painted UI accessibility needs provider-level tests

Date: 2026-12-06

A semantic tree alone does not establish the behavior exposed by an OS adapter.
AccessKit Windows maps selection of list items to Click, so history row Click
must select without copying; explicit output has its own button. UIA descriptions
use FullDescription, not HelpText. The locked adapter lacks ScrollPattern and
treats ScrollBar as read-only; use an explicitly named vertical scroll-position
slider and verify its writable RangeValue against the running application.

Keep node IDs tied to semantic operations and clip identity, including tag editor
and text-run IDs. A delayed request from another editor or hidden/filtered row
must be inert. Drain requests to modal owners. Capture the external paste target
before an AT Focus request takes foreground, not only on Invoke.

Unicode range-aware Delete, caret movement and paste must not fall through to
history commands. Activation repeats must not confirm a two-stage clear. Keep
keyboard focus valid without a screen reader. Cache focus geometry separately
from published tree updates so animation does not rebuild semantics or swallow
an update the platform still needs.

Ordinary pointer editing must also support select-all without enabling semantic
Tab navigation. Provider tests must click the search surface physically before
any SetFocus/Invoke that would activate that mode; otherwise the test masks the
ordinary-input failure. Preserve visible selection and caret feedback as well
as the ranges exposed to assistive technology.

Image focus handoff must not sleep or pump sent messages inside a UI borrow.
WM_NULL can respond while queued input is starved. Test an actual posted input
acknowledgement too. Cancel a disabled/changed target; do not turn an invalidated
destination into the ordinary no-destination copy fallback.

On Windows, root-window UIA `SetFocus` can focus the native window without
submitting the painted root's AccessKit Focus action. Exercise a visible own
control's Focus or explicit Ctrl+F6 for contextual controls; an ordinary pointer
fixture must use real hover/click so it does not silently enable semantic mode.
Only closed-companion focus reveals its hidden toolbar: gallery/history focus
must not leave a latent reveal flag after the modal closes.

An explicit next-action button must not also carry the opposite policy's current
`toggled` state. AccessKit Windows exposes a toggled Button through TogglePattern
and can omit InvokePattern. Describe current capture policy on the parent row,
keep enable/disable children as explicit Invoke buttons, and test the actual
provider pattern. Bind their identities to source and intended direction; a clip
ID can survive a duplicate copy from a different source.

For modal settings, clearing semantic keyboard focus must not consume Escape
before the modal handles Back/Close. Exercise real keyboard dispatch after AT
Focus, not only `Pet::panel_nav(Esc)`, to catch backend-only differences.

A physical cat gesture fixture must not scan for the first opaque pixel across
the entire window: a transient hover icon can disappear between sampling and
input, and an expanded window can select panel content. In a fixture that never
moves/scales the cat, retain its closed screen block, prefer an interior body
point below the toolbar, and recheck an owned neighborhood after moving the
pointer. Keep one physical click and exact output/focus assertions; log target,
current hit, menu owner, bounds and foreground on failure rather than retrying
an ambiguous click.

Inspect both first-use and already-onboarded overlays: a gesture guide painted
after a hover tooltip can hide the very control names new users need. Yield the
guide while an icon name is shown, restore it on pointer departure, and compare
both localized tooltip regions plus an actual first-profile walkthrough.
