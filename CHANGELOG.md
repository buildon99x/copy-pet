# Changelog

All notable **user-facing** changes to ClipCat are documented in this file:
new features, behavior changes and bug fixes that users can see. Internal
work (refactors, CI, build tooling, docs, dev-environment changes) is
deliberately **not** listed here — that history lives in git.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
versions follow [SemVer](https://semver.org/). Maintenance rules:

- Every PR with a user-visible change adds a bullet under **[Unreleased]**
  (`Added` / `Changed` / `Fixed` / `Removed`), written for users, not devs.
- `scripts/release.sh` turns **[Unreleased]** into the next version section
  (and refuses to release while it is empty); `scripts/release.sh verify`
  lints this file in CI.

## [Unreleased]

- Preserve staged replay/combine intent after a failed portable paste, keep target guidance through shortcut changes, and ignore modified or repeated local preference shortcuts.
- Restore the hidden Windows companion when opening its queue from the tray. Apply clipboard generation cutovers at privacy/history actions so old private copies stay skipped and new permitted copies are not lost before the next poll.
- Respect Num Lock navigation keys in portable panels while keeping numeric input available.

### Added
- Use screen readers to browse the companion, cat gallery, history, tags and queue. Ctrl+F6 starts control navigation with Tab and Shift+Tab, with a visible focus outline.
- Open cat selection and clipboard history from labeled buttons on the companion, and preview each cat's quiet petting response before choosing.
- Recognize text in a selected Windows clipboard image locally, search its words, preview the result, or copy the extracted text.
- Queue up to 16 clipboard items, reorder them, and paste them one at a time with Ctrl+Alt+J. Replay the previous item or combine text entries with newlines.
- Exclude future clipboard captures by application and automatically remove unpinned clips after 1, 7 or 30 days. Windows and macOS also skip supported confidential clipboard markers.

### Fixed
- Open the cat gallery faster when returning to it, while keeping the selected cat and preview up to date.
- Avoid duplicate search characters and unintended shortcuts when a portable window gains focus while a key is already held.
- Select and replace the complete search query with Ctrl/Cmd+A, including Korean and emoji text, without requiring control navigation mode.
- Keep Windows image output responsive while large images are prepared, and cancel stale output when the clipboard or destination changes. Preserve queue progress when preparation or focus restoration fails.
- Make gallery selection and preview modes easier to see, increase gallery label sizes, and give empty/search/paused clipboard states a useful next step.
- Keep clipboard reading surfaces opaque over busy desktops and first-use guidance readable on dark backgrounds.
- Accept normal Ctrl/Cmd+V in search and tag editors without pasting into queue or cat-selection views.
- Restore the Windows tray and cat menu's checked Paste on select setting for the embedded clipboard panel.
- Keep Windows responsive while preparing large clipboard images and their thumbnails, and avoid repeated image decoding when opening history or pasting images.
- Require a single unmodified function-key press for queue and image-text commands, preventing held keys and modified shortcuts from running those actions accidentally.
- Show remaining queue progress, distinguish completed entries and inactive shortcuts, and explain how to recover from an unavailable shortcut.
- Clear obsolete destination/failure prompts after successful queued output and show the actual shortcut while waiting for the destination.
- Clarify that Paste on select controls the embedded panel and label the panel hotkey menu as a change action.

## [2.5.4] - 2026-11-04

### Changed
- A Ragdoll in a terracotta document pocket now identifies ClipCat on Windows and
  macOS, with size-specific shell assets and a dedicated Finder/Dock icon.

## [2.5.3] - 2026-11-03

### Added
- Microsoft Store builds keep application updates under Store control and omit
  the standalone edition's self-update and registry startup controls.

## [2.5.2] - 2026-11-02

### Fixed
- macOS clipboard flyouts accept Enter on first open and after reopening, and
  restore selected clips to the clipboard for pasting into the original app.
- macOS update actions now install the universal release and restart ClipCat
  instead of opening a browser, for both bundled and standalone installations.
- macOS update installation no longer fails CPU compatibility verification on some systems.

## [2.5.1] - 2026-11-02

### Fixed
- macOS clipboard flyouts accept Enter on first open and after reopening. Selected
  clips are copied and pasted back into the original app; missing Accessibility
  permission explains how to enable automatic paste or paste manually.
- macOS update actions now download, validate and install the universal release,
  then restart ClipCat, instead of only opening a browser. Both app bundles and
  standalone binaries are supported on Apple Silicon and Intel Macs.

## [2.5.0] - 2026-10-31

### Added
- **Local affection** — click the cat without dragging for a brief breed-specific
  eye-contact, gesture and contented settle, including while locked or paused.
- **Twelve cat companions** — freely choose Ragdoll, Birman, Siamese, Bombay,
  RagaMuffin, Persian, Turkish Angora, American Curl, Munchkin, British Shorthair,
  Russian Blue or a tuxedo-pattern cat. Each has its own illustrated silhouette,
  copy reaction, expression and sleeping pose. Preview and apply from the cat
  gallery; history, tags and projects stay together.

### Changed
- macOS now uses Control+Shift+V by default, with a one-time migration from the
  old default. Shortcuts use OS registration without global input monitoring;
  registration failures explain alternate panel controls.
- **Quiet input behavior** — typing, other apps’ clicking, scrolling and hovering no longer
  animate, wake or make the cat play tap sounds. Clipboard collection remains
  expressive; shortcuts and dragging continue to work.

### Fixed
- Clicking or dragging the cat while a separate clipboard flyout is open keeps
  the flyout search intact and no longer selects a clipboard item.

### Removed
- **AI workbench entry points** — removed its menu entries, clipboard footer link
  and Ctrl/Cmd+B shortcut. Existing local project drafts remain saved.
- **Activity statistics and growth** — typing, clicks, scrolls and copies no longer
  accumulate activity counts, XP or levels. Removed statistics displays and
  level-up effects; existing clips, projects, cats and settings are preserved.
- Accessories and level-based automatic costumes, replaced by freely selectable
  cat characters. Existing saved preferences remain compatible.

### Fixed
- macOS Retina clipboard windows now keep their intended point size and render
  text at native display density. Pointer/resize coordinates follow display
  scaling, system font collections choose upright Regular faces, and secondary
  panel text has stronger contrast.
- Pausing collection or hiding the cat immediately clears remaining copy effects.

## [2.4.0] - 2026-10-30

### Added
- **Cottonball Hunter ragdoll** — an illustrated blue-eyed companion with a
  twelve-stage notice, hunt and satisfaction reaction, plus blinking, petting
  and sleep poses. Paused collection has a persistent pause badge.
- **AI request workbench** — assemble multiple clips into ordered request/code/error/constraint
  sections, save named templates with fillable variables, and keep separate project
  trays with unfinished drafts and default tags. Open it from the panel footer,
  Ctrl/Cmd+B, or the Windows tray.
- **Reviewed AI request copies** — check assembled requests locally for common
  credentials, inspect numbered replacements and the outgoing text, then confirm
  a plain-text copy. Original clips and templates stay intact; images show a
  separate-attachment reminder. No AI service or additional network connection.
- **Clip tags** — edit tags from each clip's `...` menu or Ctrl/Cmd+T, and
  find tagged text or images with `#tag` searches. Tags stay with saved history.
- **Image clipboard history on Windows** — capture screenshots and copied
  images, view thumbnails, and copy or paste them back from the history panel.
  Images support pins, tags, deletion and undo alongside text clips.

### Fixed
- Stable pet and panel states no longer repaint continuously. Copy bursts keep
  a single pending visual reaction while retaining every accepted clip; pausing
  capture or hiding the pet cancels pending copy animation.
- AI workbench drafts can now be read from start to finish with the wheel,
  PageUp/PageDown and Home/End; new edits return to the end. A scrollbar and
  visible-row range show your position.
- The AI workbench uses clearer text and compact rows independently of the
  clipboard history style, keeping its main actions visible at the default size.
- Empty AI header/footer space no longer triggers project switching, closes the
  panel, or opens the workbench; only the visible controls respond.
- Dragging the cat while the clipboard panel was open via the hotkey flyout no
  longer jumps the cat window or corrupts the saved position of the middle-click
  panel — the cat now moves normally in that case.
- The clip-size badge on large clips now reads **KB** in Korean instead of a
  stray Latin **K**.
- Cycling the panel hotkey from a corrupt/hand-edited setting now lands on the
  default shortcut instead of skipping past it.
- Loading a hand-edited clip history with an id at the very top of the numeric
  range no longer risks a crash or duplicate ids on the next copy.

## [2.3.1] - 2026-07-16

### Added
- **13 new accessories to unlock** as your cat levels up: bunny ears, a sprout,
  a daisy crown, bear ears, cherries, a butterfly, heart sunglasses, a chick, a
  sleep mask, a nightcap, a fish hat, a fish-shaped pastry and — at the very top
  — a lucky four-leaf clover. Equip them from the tray/right-click menu like the
  others.
- **Pudding accessory** — a Japanese-style caramel pudding hat (custard body,
  caramel glaze with a drip, and a cherry on top) unlocks at level 57.

### Fixed
- **Picking a clip from the hotkey popup now always pastes it** (Windows) — with
  the clipboard opened by the panel hotkey (Win+V-style), choosing an entry with
  Enter or a click reliably pastes it into the field you were typing in, instead
  of occasionally only copying it.
- **The cat no longer shudders as it dozes off** — when it falls asleep after a
  while idle, its breathing now eases smoothly into the sleeping pose instead of
  jittering for a moment at the transition.
- **Korean/CJK clip previews no longer cut off early** — long Korean (or other
  multi-byte) clips now show their full-length preview in the panel rows instead
  of being trimmed to roughly a third of the text.
- **Mixed Korean + English text now lines up on one baseline** — Hangul no longer
  floats slightly above or below the Latin letters next to it (panel rows, app
  labels, stats bubble).
- **Levelling up is more responsive and never skips an accessory** — a single
  click on the cat can now trigger a level-up on the spot, and gaining several
  levels at once unlocks and equips the newest accessory instead of silently
  passing over it.
- **XP is no longer over-counted** (Windows: auto-paste keystrokes; all
  platforms: mouse-wheel over the cat) so your level reflects what you actually
  did.
- **A clipboard entry is no longer lost after a failed paste-back** (Windows):
  if writing to the clipboard fails, a later identical copy from another app is
  still recorded in history.
- **The hotkey-fallback notice shows only once** instead of repeating when the
  configured panel shortcut is unavailable.
- **Picking a clip from the hotkey panel now pastes it** (Win+V parity, Windows):
  opening the clipboard with the panel hotkey while typing in a text field and
  then clicking a clip — or selecting it and pressing **Enter** — now pastes it
  straight into that field, instead of only copying it. (The separate
  "Paste on select" setting still controls the middle-click panel by the cat.)
- **The blue beanie's pom-pom no longer floats above the hat** — it now rests on
  the crown so it reads as a bobble hat instead of a detached dot over the cat.
- **Long pop-up notices stay on-screen and readable** — messages such as the
  macOS "enable Accessibility for the hotkey" prompt no longer render off the
  left edge; they now fit inside their pill like the first-run hotkey hint.
- **Memory no longer creeps up while resizing the clipboard panel** (Windows):
  dragging the panel's resize grip previously leaked a bitmap on every step.
- **A hand-edited or corrupt settings file self-heals** — an out-of-range size,
  sound or window-layer value no longer leaves its menu with nothing selected.
- **A failed clipboard write no longer pastes the wrong thing** (Windows): if
  writing the picked clip fails, ClipCat now skips the auto-paste instead of
  pasting whatever text was previously on the clipboard.
- **Pausing/resuming clip capture from the Windows tray menu now shows a
  confirmation toast**, matching the panel's pause icon and the macOS menu.

### Changed
- **Korean stats bubble reads natively**: the cat's "active time" now shows as
  "1시간 35분" in Korean instead of the English "1H 35M".
- **macOS/Linux: the clipboard panel toggles on middle-button release**, matching
  the Windows behavior so the middle-click feels the same across platforms.

## [2.2.0] - 2026-06-17

### Added
- **Formatting is kept when you paste** (Win+V parity): copied rich text now
  keeps its original formatting (bold, colors, links) when you pick it from the
  panel, instead of always pasting as plain text. (Windows and macOS; on Linux
  clips stay plain text.)
- **"Paste as text" per clip**: click the new "..." on a clip row — or select
  the row and press the **→** arrow — to reveal **Paste as text** and **Delete**
  buttons. "Paste as text" strips the formatting and pastes the clean text;
  press **←** to hide the buttons again.
- **Tooltips on the panel's top icons**: hovering the view / filter / pause /
  clear / language / close buttons now shows a label so it's clear what each does.
- Hovering a clip's **★** now shows a tooltip with its keyboard shortcut
  (**Ctrl/Cmd+P** pins or unpins the selected clip), so the shortcut is
  discoverable without hunting through the footer.
- **Clipboard opens at your cursor** (Win+V parity): pressing the panel hotkey
  now pops the clip list up at the text caret in whatever app you're typing
  in, instead of over the cat — so it's right where you're working and the cat
  stays put. If the focused app doesn't expose a caret (some browsers/Electron
  apps), it opens at the mouse pointer. Middle-clicking the cat still shows the
  panel by the cat as before. (Windows and macOS.)
- **Auto-paste on select** (off by default): a new "Paste on select" setting
  (tray/right-click menu) makes picking a clip paste it straight into the app
  you were just in, instead of only copying it. On Windows it returns focus to
  that app and sends Ctrl+V; on macOS/Linux it's best-effort (pastes into
  whatever is frontmost after the panel closes). Leave it off for copy-only.
- **Change the panel hotkey from the menu**: the tray/right-click menu now has
  a "Panel hotkey" entry showing the current combo — click it to cycle through
  safe presets (Win/Cmd+Shift+V → Ctrl+Shift+V → Alt+Shift+V → Ctrl+Shift+C).
  It re-registers instantly and a toast confirms the new combo. (On Linux/
  portable, press **K** while the pet is focused.)
- **First-run hint**: until you open the clipboard panel for the first time,
  the cat shows a small banner with the exact hotkey (e.g. "Clipboard:
  WIN+SHIFT+V"), so the history is discoverable from the very first launch.
  It disappears for good once you've opened the panel.
- The **About box** now explains that clips paste back with their original
  formatting, and how to paste a clip as plain text.
- A **GitHub** entry in the context menu (just below "About ClipCat") opens
  the project page in your browser.
- The clipboard panel now opens in a roomier **card view** by default: clips
  become rounded cards that wrap onto two lines, so you see more of each one.
  Switch to the **compact list** with the list/card button in the panel's
  header — your choice is remembered.
- New **Window** setting (tray menu on Windows, right-click menu on macOS)
  with three modes: **Always on top** (the default), **Normal** — the pet can
  now sit behind other windows like an ordinary one — and **Hide**. A hidden
  pet comes back from its tray icon or by pressing the clipboard hotkey.
- The clipboard panel is now yours to arrange: drag its **header** to move
  the panel anywhere — the cat stays put — and drag the **grip in its
  bottom-right corner** to resize it (a taller panel shows more clips).
  Size and position are remembered across restarts.
- **Quick copy with Ctrl+0–9** (Cmd works on macOS): while the panel is
  open, the first ten rows wear small digit badges — pressing Ctrl plus
  that digit copies the clip instantly, following whatever search or
  app filter is active. The numpad digits work too.
- New setting **"Close panel after copy"** (tray/right-click menu; `O` key
  on Linux): switch it off and the panel stays open after copying, so you
  can grab several clips in a row. On by default.

### Changed
- The per-clip **pin (★) moved to the right** side of each row, and the row's
  delete moved into the new "..." menu (the always-visible delete "X" is gone) —
  a cleaner, less cluttered row.
- **Smarter panel search**: type several words and only clips matching
  *every* word are shown (the words can match the text or the source app),
  and results are ranked by relevance — matches at the start of a word, or
  where your whole phrase appears together, float to the top.
- The **clipboard hotkey (Win+Shift+V / ⌘+Shift+V) now always brings the panel
  to the front** instead of toggling it shut. If the pet is set to *Normal* and
  sitting behind other windows, or *Hidden*, pressing it reveals and focuses the
  panel every time. (Close the panel with Esc or its ✕ button.)
- **Each clip row shows more of its content.** Multi-line clips are flattened
  onto the row (so you see past the first line), the first few characters are
  bolded for quick scanning, and the text is a touch smaller to fit more in.
- The **clipboard panel now keeps one fixed (normal) size** no matter which
  pet size — small, normal or large — you choose. The cat still grows and
  shrinks; the panel stays comfortably readable.
- **The pet and the panel now move independently.** Dragging the cat slides
  only the cat — the open panel stays exactly where it is — just as dragging
  the panel's header already moved only the panel.
- The hover **stats bubble now uses your system font** instead of the
  built-in pixel font, matching the panel's typography.
- **Holding a key no longer farms stats**: key auto-repeat is ignored, so
  the key counter (and its XP) only advances once per actual press.

### Removed
- The built-in 5×7 pixel font and the hand-drawn vector Hangul are gone;
  every text surface renders with fonts read from your OS. (On a system
  with no usable font at all, text shows as placeholder boxes.)

### Fixed
- The clipboard panel **no longer opens off-screen**. When the cat sits near
  a screen edge — or its remembered panel position would reach past the
  monitor — the panel now slides itself fully into view as it opens, with the
  cat staying exactly where it is. You can still drag the panel partly off the
  edge yourself; it just won't get stuck there next time you open it.
- **The shown panel hotkey now matches what actually works.** When Windows
  reserves your configured combo (Win+Shift+V belongs to Windows' own
  clipboard history) ClipCat falls back to Ctrl+Shift+V — it used to do this
  silently, so the menu and hint showed one combo while a different one
  opened the panel. ClipCat now pops a short toast explaining the swap, and
  keeps your chosen combo saved so it works again once whatever holds it is
  freed (e.g. you turn off Windows clipboard history).

## [2.1.0] - 2026-06-12

### Added
- Deleting a clip is now forgiving: every delete (and even "clear all") can
  be undone with **Ctrl+Z** while the panel is open, and the clear-all
  button asks for a confirming second press (it turns red and shows a toast
  first) instead of wiping the history on a single click.
- The clipboard panel is fully keyboard-driven: besides the existing
  arrows/PgUp/PgDn/Enter/Del/Tab/Esc, **Home/End** jump to the first/last
  clip, **Ctrl+P** pins/unpins the selected clip (the selection follows it
  as the list re-sorts) and **Ctrl+Z** restores deleted clips. A help line
  in the panel footer lists the shortcuts.
- Every panel row now shows its source app's color dot (the same color as
  that app's fish badge), so clips are recognizable by app at a glance;
  large clips also show their size next to the timestamp.
- ClipCat can now keep itself up to date: once a day it checks GitHub for a
  newer release and the cat shows a toast when one exists. On Windows, pick
  "Update to vX.Y.Z and restart" in the tray menu and ClipCat downloads the
  new version and restarts itself; on macOS/Linux press **U** to open the
  download page. The check is on by default, can be turned off via "Check
  for updates automatically" in the tray menu (or `auto_update` in
  `state.json`), and sends nothing — it only reads the latest version
  number from github.com.
- The clipboard-panel hotkey now also works globally on macOS and Linux:
  **Cmd+Shift+V** on macOS, Super+Shift+V on Linux (the `win` modifier in
  the configurable spec maps to the OS's super key). macOS needs the same
  Accessibility permission the cat already uses; on Linux it requires X11.
- Clipboard history can now be filtered by the app a clip was copied from:
  a funnel button in the panel header (or the Tab key) cycles through the
  source apps, the active filter shows as a chip in the search box, and Esc
  clears it. Search and the app filter combine.
- The panel hotkey is configurable via `hotkey` in `state.json`
  (e.g. `"ctrl+alt+c"`); invalid values fall back to the default.
- macOS: right-click the cat for a full context menu at parity with the
  Windows tray — clipboard panel, pause capture, always-show-stats, Size /
  Accessory / Sound / Language submenus (with check marks; locked accessories
  greyed until their level), lock position, run at login, automatic updates,
  reset stats (with a confirmation), About, an "update to vX.Y.Z" item when a
  release is found, and quit.

### Changed
- The clipboard panel is much roomier and easier to read: 8 visible rows
  (was 6), taller rows, larger text and bigger header buttons.
- Picking a clip (Enter or click) now closes the panel so you can paste
  right away — reopen it with the hotkey or middle-click.
- Hovering a row's delete ✕ highlights it in red, so destructive clicks
  are obvious before they happen.
- Settings and clipboard history are now written to disk atomically, so a
  crash or power loss mid-save can no longer corrupt them.
- The clipboard panel and toast messages now render in your system's UI font
  (Segoe UI / Malgun Gothic on Windows, with sensible equivalents on
  macOS/Linux) for much better readability. The cat's hover stats tooltip
  keeps the cozy pixel font. Nothing is bundled or downloaded — the font is
  read from the OS.
- The default clipboard-history hotkey is now **Win+Shift+V** (was
  Ctrl+Shift+V). If another app already owns the combination, ClipCat
  automatically falls back to Ctrl+Shift+V; the panel footer and tray menu
  always show the hotkey that is actually active.
- macOS: the cat now floats on your desktop with a transparent background,
  like the Windows build, instead of sitting on a solid rounded card.

### Fixed
- macOS: ClipCat no longer crashes the moment you press a key (e.g. Ctrl+C) on
  macOS 15. If the Accessibility permission needed for the global hotkey and
  the keyboard/mouse "tap along" hasn't been granted, the cat now shows a hint
  pointing you to System Settings and keeps running normally instead of failing
  silently.

## [2.0.0] - 2026-06-12

### Added
- ClipCat: every system-wide text copy is captured into a local, searchable
  clipboard history — the cat eats a fish badged with the source app.
- Clipboard panel (Ctrl+Shift+V or middle-click): search, pin, delete,
  clear, copy-back, keyboard navigation, capture pause.
- Source-app name and real app icon on the fish badge (Windows).
- Copies grant XP and count in the daily stats bubble.

### Changed
- Renamed from DeskCat to ClipCat; existing DeskCat settings and autostart
  registration migrate automatically on first launch.

## [1.0.0] - 2026-06-12

### Added
- DeskCat: a desktop pet cat that taps along with your typing and clicking,
  earns XP, levels up and unlocks accessories. Bilingual UI (English /
  Korean), tray menu, autostart, local-only persistence.
