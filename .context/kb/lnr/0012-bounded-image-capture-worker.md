# LNR-0012: Large clipboard image conversion blocked the native message loop

- Date: 2026-11-30 · Area: Windows capture and performance

## Evidence

A release 2048×1536 synthetic PNG took about 67 ms to normalize, 141 ms to
validate again at insertion and 142 ms for its first thumbnail. The actual app
missed a 100 ms WM_NULL response deadline during capture (maximum 108.31 ms).
Repeated base64 decoding also made image output take about 149 ms.

## Fix and invariants

Close the clipboard after copying bounded available raw formats. Prepare images,
thumbnails and source icons on one FIFO worker. Deliver validated images without
decoding again. Initialize loaded thumbnails from pixels already decoded during
validation. A byte lookup replaces the branch-heavy base64 decoder without
changing its accepted input or malformed-input checks.

Reserve raw bytes plus conservative text/output allowances before copying large
buffers. Include queued, active and completed work until delivery. A tiny
compressed input can expand into a larger canonical PNG/base64 result. The
single active decoder's scratch memory is separate and bounded by image limits.
Saturation retries the latest generation; never copy a rejected 144 MiB snapshot
on every 33 ms tick. Never acknowledge a generation replaced before acquisition.

Do not reject an accepted FIFO result merely because a newer ordinary copy
exists. Revoke by privacy/history epochs and retention instead. Keep a result's
permit until UI delivery so ordinary Quit cannot exit before saving the last
accepted copy. Continue pumping rather than joining the converter on the UI.

Windows GetClipboardData can still wait on another application's delayed
rendering, even when only discovering its size. Moving decoding off-thread does
not remove that OS boundary. Report measured flows and this limit separately.
