# ADR-0018: Twelve cats, one detailed animation cache

> Input, growth, body-click behavior and frame/cache counts are superseded by
> [ADR-0021](0021-local-affection-and-private-companionship.md).

- Status: Accepted
- Date: 2026-10-30
- Supersedes the single-cat restriction in ADR-0017.

## Context

The user replaced accessories with twelve freely selectable characters and
approved individual appearance sheets. Breeds must differ in anatomy, pose,
expression and copy action. Frequent keyboard/mouse reactions are unwanted.

## Decision

Embed a normalized 960×720 RGBA PNG per character, with sixteen 240×180 frames.
The offline Rust `prepare_cat_atlas` example accepts measured source rectangles,
uses one scale per character, and aligns visible feet after resampling. Original
large artwork is retained outside the executable. No new dependency, runtime
network access, GPU, or asset service is introduced.

`CatKind` stores stable IDs and authored timing/mouth tracks. A `Pet` owns one
replaceable `CatArt` (2,764,800 bytes); there are no per-breed global caches.
The picker retains twelve 108×81 thumbnails (419,904 bytes) and only one reduced
sixteen-frame 120×90 preview (691,200 bytes). Temporary decoding is sequential.
Synchronous decode avoids queues and stale async selections; measure release
latency and reconsider only if it becomes perceptible. A replacement is decoded
before dropping the previous art, so transition peak memory is separate from
steady-state cache size.

Input hooks continue statistics and hotkeys. Input activity, body clicks and
hover do not drive character reactions, sound or waking. A captured copy wakes
the selected cat and plays its short authored cycle. Stable idle/sleep frames do
not continuously repaint. Pause/hide clear the entire copy effect state.

## Compatibility

`cat_kind` is a stable string with Ragdoll fallback for missing, unknown or
malformed values. Old accessory data is ignored. Cat changes, level progression
and statistics resets preserve the selected character; history and AI projects
remain independent. Tuxedo is described as a coat pattern, not a breed.

## Consequences

Compressed distribution size grows with twelve embedded atlases; retained
detailed art does not grow when switching cats. Each art revision requires
checking contours, baseline, anatomy, mouth alignment, copy timing, small sizes
and bright/dark backgrounds. Native Windows behavior requires OS-level checking
in addition to cross-target builds and Linux desktop smoke tests.

## 2026-12-06: Retain the compact gallery asset bundle

Gallery construction decoded twelve complete atlases for thumbnails on every
open, plus one atlas for the selected preview. A headless release benchmark on
one logical CPU at BelowNormal measured a 75.92 ms median Pet gallery open;
twelve thumbnail decodes and resampling accounted for 66.15 ms. This left too
little scheduling headroom for the strict 100 ms native input budget.

`Pet` now owns one compact pixel bundle for its lifetime, lazily constructed on
the first gallery open. Ownership moves into `CatPicker` while open and back to
`Pet` on close. The bundle contains twelve 96×72 thumbnails (331,776 bytes) and
one current-kind twenty-frame 120×90 preview (864,000 bytes), totaling 1,195,776
pixel bytes. A different highlighted or persisted cat replaces that one reduced
preview; it never adds another per-kind cache. The selected detailed `CatArt`
ownership and existing twenty-to-twenty-four-frame loader limit are unchanged.

Only pixels and their preview-kind key are retained. Every open creates fresh
picker selection from the persisted current cat, mode, timing and geometry;
the panel cursor is cleared. No startup preload, background task, detailed
atlas cache, asset changes, dependency or drawing-quality change is added.
Reopening an unchanged kind performs no PNG decode. Reopening after previewing
another cat without applying it performs one preview decode, not twelve new
thumbnail decodes. The first open remains synchronous and must be measured.

Tests count decodes on the calling test thread, compare full rendered gallery
pixels in both languages and densities, cover close routes and cat changes,
and verify the exact compact and detailed pixel budgets. A new native binary
still requires actual responsiveness and long-run validation; the failed old
two-hour run is not converted into a pass by this optimization.

The same headless CPU-mask-0x1/BelowNormal comparison measured 10.15 ms median
and 11.67 ms maximum for thirty reopenings after the soak's next-cat/copy-preview
and cancel pattern. The first lazy open took 75.44 ms. Warm gallery painting
remained 0.77 ms median. These isolate construction costs; native scheduling,
presentation and the unchanged long-run deadline still need separate evidence.
