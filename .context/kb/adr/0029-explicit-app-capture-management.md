# ADR-0029: Explicit app capture management without a first-copy prerequisite

Date: 2026-12-11
Status: Accepted

The source-exclusion menu previously depended on names already present in clip
history. An empty history hid the entry itself, and adding a new app required an
undisclosed first copy. The owner approved a dedicated app-management screen,
explicit capture switches and a contextual history action.

Keep `excluded_sources` as the authoritative, case-insensitive policy. Add a
bounded convenience catalog of explicitly selected source keys/display names to
settings so enabling an app does not unexpectedly erase its management row.
The convenience catalog is limited to 256; enabled metadata can be discarded to
make room, but excluded policy is never evicted. Existing exclusion limit is 128.
No executable paths, window titles, user input, activity counts or timing are
stored by this feature. Legacy settings remain readable.

The shared core owns management/search/selection/Undo and painting. Native and
portable backends enumerate running app identity on explicit Add/Refresh only,
using one bounded off-thread catalog request and one replaceable pending request.
Windows uses visible-window process identity, macOS running-app identity, X11
client application class. These must match the existing capture source keys.
Unsupported discovery reports an unavailable state while known policies remain
editable. Do not add startup scans, periodic discovery, external app accessibility
text reads, input hooks, network calls, icon packages or a new UI framework.

All entry paths reuse the same explicit source-policy mutation and action-time
generation cutover. Undo restores a prior policy only if the expected resulting
policy is still current. Closed or replaced surfaces reject old catalog replies
and accessibility actions. Existing clips are not retroactively removed.

Companion entry controls become local-hover cat/clipboard icons with localized
tooltips. Explicit keyboard/assistive focus can reveal them, and focus loss clears
that focus-driven visibility. Invisible controls neither hit-test nor accept
stale AT activation. The cat remains quiet during hover; no haptic hardware,
sounds, global input monitoring or idle repaint loop is added.

Verify no-history app selection, strict policy/Undo/retention boundaries, bounded
discovery, KO/EN manager/editor semantics, hidden/visible icon input, geometry and
ordinary rich/plain/image history output on the real backends.
