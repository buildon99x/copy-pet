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
