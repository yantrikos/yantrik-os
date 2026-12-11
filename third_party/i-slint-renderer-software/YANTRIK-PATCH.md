# i-slint-renderer-software 1.17.1, patched (#1664)

Upstream 1.17.1 with one change in `lib.rs`: a `RepaintBufferType::NewBuffer` frame (a full repaint)
also records the whole window as `prev_frame_dirty`. Upstream leaves the older value there, so the
next `SwappedBuffers` frame repainted only (its own damage + the damage of the frame before the
full repaint) into a buffer that is older than that, and what changed in between stayed stale in
that buffer: the screen then alternated between a right and a half-applied picture.

Drop this directory and the `[patch.crates-io]` entry when Slint carries the fix upstream.
