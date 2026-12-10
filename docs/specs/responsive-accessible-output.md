# Responsive output and accessible companion

Updated 2026-12-11

Large Windows image selection must return to the message loop before PNG decoding or DIB conversion. A worker holds at most one active and one replaceable pending image. Completion revalidates the capture epoch, clipboard generation, retained clip identity, and original paste target before writing. A newer clipboard generation cancels the pending write. No worker joins block the UI thread.

The painted companion, gallery, clipboard history and tags expose localized roles, names, bounds, focus, selection, editable values and explicit actions through the operating system accessibility API. Only visible controls participate. Node identities remain stable across filtering and reorder; stale requests are rejected. Clipboard previews are bounded and never announced as a live stream. Search and tags support Unicode selection and editing. Ordinary shortcut behavior remains available.

Ordinary search select-all does not require control-navigation mode or change Tab filtering. Selection and caret feedback use the same clipped text viewport as the renderer, keep the active caret visible in long queries, and preserve the magnifier and source chip. A single field-local raster is cached independently of semantic publication; caret blinking does not rebuild it.

Use AccessKit for the shared tree, native Windows UI Automation, and winit platform adapters. No external application text is queried. No global input hooks or new network capability is introduced.

Acceptance includes native and portable release checks, actual Windows interaction and screen reader checks, exact clipboard/paste acknowledgements, a normal preflight and a two-hour constrained synthetic soak. The constrained run uses one CPU and a 512 MiB process job limit. This simulates resource limits and does not establish performance on physical low-end hardware. Samples include heartbeat latency, process CPU, private/working memory, handles, GDI objects and threads. Warm-up and active/idle phases remain distinguishable. The default harness requires a private window station and fails closed if creation is denied. Explicit interactive mode requires prior authorization for exclusive screen and clipboard use, an isolated synthetic profile, ownership checks and local-only profiles. It never changes OS security policy. Physical foreground paste/focus and assistive technology E2E run separately.
