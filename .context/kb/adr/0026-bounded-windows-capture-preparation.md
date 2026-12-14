# ADR-0026: Bounded native Windows clipboard preparation

- Date: 2026-11-30
- Status: Accepted

## Context

Release measurements of a 2048×1536 image showed normalization, duplicate
validation and first-thumbnail decoding on the native message thread. The real
app missed a 100 ms response deadline. Clipboard reads also held the OS lock
while converting images and resolving cold source icons.

## Decision

Keep clipboard ownership, privacy checks and raw handle access on the native
thread. Discover available candidate sizes and reserve capacity before copying
large blobs. Close the clipboard before conversion and icon extraction.

Use one FIFO worker for accepted text and image snapshots so later text cannot
overtake an image. Reserve at most eight outstanding captures and 192 MiB,
covering raw candidates plus conservative text/canonical-output/preview/metadata
allowances until UI delivery. A single decoder has additional bounded scratch
memory under existing image limits. Do not allocate repeated rejected snapshots
on UI retries; saturation coalesces not-yet-accepted copies to the latest
clipboard generation.

PreparedImage privately carries validated canonical image data and its small
thumbnail, not full-resolution pixels. Public insertion still validates arbitrary
images. Loading history initializes thumbnails using pixels already decoded for
validation. No new dependency, input hook or network operation is introduced.

Commit observed clipboard identities only after the corresponding snapshot was
handled/accepted. Reject stale generations before reading. Deliver accepted FIFO
results across later ordinary copies, but reject privacy/history epoch changes
and expired work. Stop accepting captures on ordinary Quit and keep pumping until
accepted results are delivered; never join the converter on the UI thread.

## Consequences and limits

Capture normalization, thumbnails and cold icon work no longer block message
dispatch. A later ordinary copy does not discard an already accepted earlier
copy. Pending work can be revoked by pause, exclusion, delete, clear or retention
changes. The queue and result channel are bounded and output reservations remain
live through delivery.

Windows delayed rendering can still block GetClipboardData while discovering or
copying another app's formats. This decision does not add an external-owner
timeout. Forced process termination and the updater's existing restart path do
not share the ordinary-Quit drain guarantee. As of 2026-12-06 image output also
uses a bounded worker: one active conversion and one replaceable pending intent.
The UI revalidates clipboard generation, privacy epoch, retention, queue ticket
and the immutable paste destination before committing prepared PNG/DIB bytes.
Busy clipboard locks retry on a later tick, with a five-second request deadline.
