# Companion-first UX — updated 2026-12-11

The primary audience chosen by the owner is desktop-cat companionship. The
clipboard is a useful secondary memory, not a productivity dashboard. Keep the
quiet local silhouette affection, free twelve-cat choice, bounded copy response,
offline artwork and no activity/input monitoring. Preserve existing worktree edits.

## Implemented direction

- Local hover reveals cat-face and clipboard icon controls in the space above
  the cat. Tooltips name them; explicit keyboard/assistive focus can reveal them
  without a pointer. Hidden controls do not hit-test or accept stale actions.
  Opening either never counts as affection. Share drawing/hit/focus geometry at
  all cat scales and keep the idle companion free of permanent entry labels.
- First-use guidance explains click to pet and drag to move. Tooltips/toasts and
  copy decorations must not cover the two primary entry buttons. No idle motion,
  notification schedule, attention tracking, reward counter or new network feature.
- The gallery previews affection as well as idle/copy/sleep, shows its selected
  card/mode without relying only on color, and uses more legible labels. Applying
  remains explicit; browsing or closing must preserve the active cat/history.
- Empty/search/paused clipboard states explain a concrete next step.
  Search and tag editors accept explicit Ctrl/Cmd+V, using the existing Unicode
  input limits and selected-tag replacement. The gallery and closed panel ignore
  editor paste commands. Editing text preserves the current clipboard contents.
  Reading surfaces are opaque warm-white instead of showing desktop text through
  them. Rounded gallery cards/buttons match the companion controls; labels and
  silhouettes have separate space. First-use captions have an opaque backing for
  dark desktops. Nominal foreground/background contrast was calculated separately
  from full accessibility testing.

## Evaluation, not assumptions

1. Beyond the request: inspect first contact, discovery, mistakes/cancellation,
   motion interruption, off-screen placement, scale and recovery, not only beauty.
2. Raw material: actual app, renderer, input routes, persisted settings contracts,
   twelve authored timelines/atlases, existing tests, screenshots and prior failures.
3. Methods: task-based cognitive walkthrough, heuristic review, actual native and
   Windows Portable input, before/after renderer captures, bounded-cache and gesture
   regressions. Use Microsoft accessibility guidance and NN/g recognition/recall as
   evaluation criteria, not as proof of usability.
4. Independent checks: failing-then-passing regressions, unchanged existing suites,
   OS focus/output behavior, image/layout checks and observable task outcomes.
   They do not substitute for fresh human participants.
5. Blind spots: screen-reader/UI Automation exposure of custom-painted widgets,
   system text scaling/high contrast, touch and motor impairments, mixed DPI,
   macOS/Linux behavior and long-term emotional attachment need separate validation.
   Do not claim that everyone can use it or that preference/retention improved.

## Human validation still required

Recruit people unfamiliar with ClipCat, including a keyboard/screen-reader user.
Without coaching, ask them to pet/move the cat, choose and preview another cat,
cancel then apply, retrieve a copied phrase, and distinguish sleep from paused
collection. Record completion, wrong turns, requests for help and preference in
consented moderated notes; collect no in-app activity telemetry. Compare the old
and new build with task order balanced. Acceptance targets are hypotheses: all
primary tasks completed without shortcut memorization; no accidental apply or
clipboard output; participants can explain the companion/memory relationship.

Sources:
- https://learn.microsoft.com/en-us/windows/apps/design/accessibility/accessibility-checklist
- https://learn.microsoft.com/en-us/windows/apps/design/accessibility/accessible-text-requirements
- https://www.nngroup.com/articles/recognition-and-recall/
