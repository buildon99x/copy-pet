# LNR-0014: Gallery reopening decoded all twelve atlases again

Date: 2026-12-06

The one-CPU, 512 MiB, BelowNormal native soak exceeded its strict 100 ms input
limit on a gallery-open click after about 47 minutes. That run failed and was
cancelled; it is not two-hour acceptance evidence.

The companion's mouse-down path constructs the gallery synchronously. Painting
and native presentation happen later. A separate headless release diagnostic,
with target affinity mask 0x1 and BelowNormal verified, measured gallery open
at 75.92 ms median. Twelve full-atlas thumbnail decodes/resampling took 66.15 ms;
the selected compact preview took 9.91 ms. Warm gallery painting was 0.79 ms,
and full semantic tree generation was 0.01 ms. Do not infer a paint or
accessibility regression merely because the UI is painted into a bitmap.

Retain one Pet-owned compact asset bundle across close/reopen: twelve already
reduced thumbnails and only one preview kind. Move the bundle instead of
cloning it or retaining picker interaction state. Same-kind reopening needs no
PNG decode. The actual soak highlights the next cat then cancels; reopening in
that flow must restore the persisted cat and decode exactly one replacement
preview. A cache test that exercises only unchanged-kind reopening would miss
that important case.

After this bounded reuse, thirty matching cancelled-preview reopenings measured
10.15 ms median and 11.67 ms maximum on the same CPU/priority. The first lazy
open was 75.44 ms. An uncached constructor control still had a 218.06 ms wall
outlier, reinforcing that reduced CPU work is headroom, not a scheduling
guarantee. Process CPU times are quantized; sub-millisecond phases can report
zero CPU ticks, so use wall-time distributions for those small phases.

Keep release-only before/after measurements separate from native input and
presentation evidence. Pin the benchmark target like the app, move observers
and compilers off that CPU, and never measure alongside a compiler. The bounded
cache removes construction work; it cannot prove that Windows scheduling will
meet a long-run deadline. Rerun the unchanged strict native acceptance test.
