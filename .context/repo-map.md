# Repository map

File-by-file roles for ClipCat. This is **reference**, loaded on demand — it is
deliberately *not* part of the always-on `AGENTS.md` steering, so it never costs
context on every turn. Read it when you need to find where something lives; the
*why* lives in `AGENTS.md` (`## Architecture`) and the ADRs, this is the *where*.

```
src/
  main.rs              thin entry → clipcat::platform::run()
  brand_icon.rs        selected C icon foreground composition; embedded 256px derivative
  lib.rs               module wiring
  accessibility.rs     bounded visible semantics, stable identities, Unicode editing and local actions
  pet.rs               Pet: platform-agnostic simulation, fish animation,
                       clip/panel orchestration + scene building
  ai_workbench.rs      legacy local project/draft compatibility; no app UI entry points
  capture_policy.rs    portable source permissions shared by the watcher and UI delivery queue
  app_manager.rs       app capture management, running-app picker and bounded local Undo
  capture_boundary.rs  action-time generation/epoch cutovers supplied by backend callbacks
  clipboard.rs         ClipStore: text/image history, tags + clips.json persistence
  clip_image.rs        bounded PNG storage, Windows DIB conversion and thumbnails
  panel.rs             clipboard panel UI state, dynamic Layout geometry
                       (user-movable/resizable card), hit testing, drag zones
  render.rs            illustrated cat composition, vector fish/panel/bubble/icon
  sysfont.rs           system-font text for everything drawn (ab_glyph,
                       ADR-0007/0011); hollow tofu box for uncovered glyphs
  viewport.rs          logical/physical density conversion at the macOS boundary (ADR-0019)
  hotkey.rs            panel-hotkey spec parsing ("win+shift+v") + display label
  cat.rs               stable twelve-character catalog, authored timings and mouth tracks
  cat_picker.rs        free selection gallery, static thumbnails and explicit small preview
  hunter_art.rs        one replaceable selected-character frame cache (ADR-0018)
  hunter_motion.rs     legacy pure ragdoll frame-selection compatibility wrapper
  i18n.rs              every user-visible string, English + Korean
  sound.rs             synthesized SFX; winmm on Windows, no-op elsewhere
  state.rs             Persist (JSON), settings and stable selected cat
  update.rs            optional self-update (ADR-0009): daily GitHub release
                       check via system curl; exe swap + relaunch on Windows
  menu.rs              platform-agnostic context-menu model (entries, actions,
                       check state); Pet::build_menu / apply_menu_action drive
                       it. Native menus (macOS NSMenu) just render it — so the
                       whole menu is unit/e2e testable without a GUI.
  platform/
    app_catalog.rs     on-demand bounded background running-app identity snapshots
    mod.rs             selects exactly one backend by cfg
    windows.rs         native Win32 layered window + RegisterHotKey + clipboard
                       listener + global panel hotkey (default Win+Shift+V,
                       fallback Ctrl+Shift+V) + Shell tray. The hotkey opens
                       the panel as a caret-anchored flyout in a *second*
                       focusable layered window (ADR-0013); middle-click keeps
                       the embedded panel.
    portable.rs        winit + softbuffer + arboard, output-only rdev paste
                       (macOS/Linux,
                       and Windows --feature portable). On macOS the hotkey
                       opens the panel as a caret-anchored flyout in a second
                       winit window (ADR-0013); Linux keeps the embedded panel.
    registered_hotkey.rs portable shortcut bridge: Windows message queue and
                       X11 XGrabKey; explicit Wayland failure, owned cleanup.
    mac_hotkey.rs      Carbon RegisterEventHotKey on the main run loop; no
                       input monitoring permission, event taps or TIS calls.
    mac_present.rs     macOS-only transparent presenter: pushes the pixmap to
                       the window's CALayer as a CGImage with alpha, so the pet
                       floats with a transparent background (ADR-0003 update)
                       instead of softbuffer's opaque card.
    mac_menu.rs        macOS-only native NSMenu shown on right-click; renders
                       the platform-agnostic menu::MenuEntry tree (submenus,
                       check marks, disabled items) and returns the chosen
                       menu::MenuAction. The portable tray-menu stand-in.
    mac_dialogs.rs     macOS-only NSAlert dialog (About box) — the parity of the Windows MessageBoxW.
    mac_autostart.rs   macOS-only "run at login" via a ~/Library/LaunchAgents
                       plist (parity of the Windows HKCU\Run value).
    mac_caret.rs       macOS-only text-caret read for the flyout (ADR-0013):
                       Accessibility API (AXBoundsForRange), geometry only —
                       never element text; falls back to the mouse cursor.
  bin/gen_icon.rs      exports Windows ICO, macOS iconset/ICNS, masters and size review
examples/preview.rs    renders representative frames to PNGs (headless review)
examples/font_diagnostics.rs  selected font face/weight/coverage inventory and samples
examples/review_at_density.rs  actual renderer 1x/2x clipboard/gallery previews
examples/gallery_headless_bench.rs  isolated release gallery construction/render cost breakdown
examples/prepare_cat_atlas.rs  offline measured sprite extraction and foot alignment
tests/e2e.rs           end-to-end core flows through the public Pet API
tests/release_script.rs  e2e of scripts/release.sh in a scratch git repo (unix)
build.rs               embeds icon + version info on Windows hosts
scripts/release.sh     the release path: gates, bump, CHANGELOG rotation, tag,
                       atomic main/tag push (scripts/release.cmd = Windows wrapper)
scripts/production.py  published-release validation, production promotion and audit
tests/test_production.py  real Git remote promotion/recovery regression tests
scripts/ci_windows_ocr.ps1  select and verify installed English/Korean OCR on ephemeral hosted Windows CI
scripts/validate_linux_workflows.py  isolated CI Xvfb clipboard capture and native-panel smoke
docs/releasing.md     main/production contract and failed-release recovery
CHANGELOG.md           user-facing changes only — see policy in its header
assets/clipcat.ico     the embedded app icon — generated, not hand-edited
assets/clipcat.icns    macOS Finder/Dock icon, copied into Resources before signing
assets/brand/          selected C derivative, platform masters, native sizes and review
assets/cottonball-hunter.png  selected illustrated ragdoll atlas (ADR-0017)
assets/cats/*.png      twelve normalized release atlases (ADR-0018)
art/catalog.json      original/revision/prompt/reference/runtime asset graph and SHA-256
art/originals/         byte-preserved generated source sheets (development only)
art/references/        frozen sixteen-frame generation inputs from Git
art/prompts/           verbatim recovered prompts, known arguments and explicit gaps
art/tools/assets.py    standard-library asset verification and temporary atlas rebuild
assets/screenshot.png  README screenshot
docs/specs/            product & technical specs
.claude/skills/release/  project skill that drives scripts/release.sh
.context/kb/adr/       architecture decision records (why)
.context/kb/lnr/       lessons & near-misses (what bit us)
.github/workflows/     CI: builds Windows + macOS; PR Linux X11/Xvfb validation; changelog
                       lint runs on Ubuntu; v tags publish the GitHub release
                       + the binaries the in-app updater downloads
```
