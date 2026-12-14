# ADR-0028: Shared semantics and operating system accessibility adapters

Date: 2026-12-06
Status: Accepted

ClipCat paints its UI into a bitmap. Window titles alone provide no operable controls to screen readers. Implementing UIA, NSAccessibility and AT-SPI separately would duplicate role, text-selection, event and lifecycle rules across backends.

Use AccessKit 0.25.2 with accesskit_windows 0.35.2 for Win32 and accesskit_winit 0.34.2 for portable windows. The shared model owns visible control identities, localized metadata, selection and validated commands. Adapters are created before first show; AT action callbacks enqueue onto the UI thread. Clipboard output continues through existing backend pathways. External accessibility text is never read.

This adds platform accessibility dependencies, including a second Windows binding version and Linux D-Bus support. Accept the cost for actual platform interoperability instead of custom COM/Objective-C/D-Bus implementations. Accessibility tree generation is bounded to visible controls and adapter activation; no per-frame history-wide scan or unsolicited live clipboard announcement is allowed. Measure binary size, idle resources and active accessibility behavior in release builds.

AccessKit Windows 0.35.2 does not provide UIA ScrollPattern, and consumer 0.39.2 treats Role::ScrollBar as read-only. Expose the painted scroll-position ranges as vertical sliders with localized scroll labels, writable RangeValue, keyboard paging, and actual scrollbar geometry. Verify writability and navigation to both ends through the real provider; do not substitute a tree-only scroll assertion. An upstream adapter change can restore a dedicated scrollbar role after the same E2E contract passes.

References: https://accesskit.dev/ and https://docs.rs/accesskit_winit/0.34.2/accesskit_winit/struct.Adapter.html
