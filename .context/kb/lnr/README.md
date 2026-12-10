# Lessons & Near-misses (LNR)

Short notes on trial-and-error: a symptom we hit, the real cause, the fix, and
the takeaway. These are the things that cost time and are easy to repeat — read
before touching the related area.

| # | Lesson | Area |
|--:|--------|------|
| [0001](0001-softbuffer-no-alpha.md) | softbuffer can't carry per-pixel alpha → black rectangle | portable render |
| [0002](0002-debug-vs-release-cpu.md) | Debug tiny-skia is ~10× slower; benchmark CPU on release | performance |
| [0003](0003-rdev-winit-threading.md) | Historical rdev threading; superseded by registered shortcuts (ADR-0020) | portable input |
| [0004](0004-cargo-cross-platform-deps.md) | "optional on Windows, required elsewhere" dependency layout | build/cargo |
| [0005](0005-macos-tis-eventtap-crash.md) | Historical macOS TIS crash; do not restore input listeners (ADR-0020) | portable input (macOS) |
| [0006](0006-auto-paste-foreground-capture-order.md) | Auto-paste captured our own window as the target on the hotkey path | Windows backend (auto-paste) |
| [0007](0007-flyout-paste-gated-on-unreachable-setting.md) | Win+V flyout never pasted: gated on a setting unreachable on the Windows tray menu | core pick contract + Windows backend |
| [0008](0008-flyout-paste-hide-before-paste-race.md) | Win+V flyout paste dropped intermittently: hid the flyout before restoring foreground; held Shift corrupted Ctrl+V | Windows backend (auto-paste) |

| [0009](0009-macos-flyout-initial-focus.md) | Initial Cocoa focus loss dismissed flyout before Enter; native paste needs explicit Command flags | macOS clipboard |

| [0010](0010-apple-lipo-argument-order.md) | Put the input before `-verify_arch` for strict Apple lipo parsing | macOS updater / CI |
| [0011](0011-windows-clipboard-fixtures-and-extended-navigation.md) | Retry fixture locks; distinguish extended navigation from keypad input | Windows validation |
| [0012](0012-bounded-image-capture-worker.md) | Reserve raw and output bytes before copying; preserve FIFO and privacy epochs | Windows performance |
| [0013](0013-painted-ui-accessibility-contracts.md) | Real provider actions, stable identities, Unicode editing and nonblocking focus | Accessibility / Windows output |
| [0014](0014-gallery-reopen-decode-cost.md) | Repeated thumbnail atlas decoding consumed gallery input headroom | Gallery / performance |
| [0015](0015-cargo-test-artifact-metadata.md) | Resolve test binaries through Cargo JSON and require fresh evidence | Validation / macOS CI |
