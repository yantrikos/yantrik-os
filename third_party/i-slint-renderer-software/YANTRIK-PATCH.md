# i-slint-renderer-software, patched (#1664)

Upstream crate: i-slint-renderer-software
Version: 1.17.1
Why vendored: Slint's software renderer leaves a stale `prev_frame_dirty` after a full (`NewBuffer`) repaint, so the next `SwappedBuffers` frame is drawn into an older buffer with too little damage and the screen alternates between a right and a half-applied picture (#1664). Drop this directory and the `[patch.crates-io]` entry when Slint carries the fix (report text: UPSTREAM.md).
Upstream issue: not filed yet, see UPSTREAM.md

## Diff

Against `i-slint-renderer-software` 1.17.1 as published on crates.io (only `lib.rs` differs; `Cargo.lock`, `Cargo.toml.orig` and `.cargo_vcs_info.json` were left out):

```diff
@@ -624,6 +624,10 @@
                     RepaintBufferType::NewBuffer => {
                         renderer.dirty_region = LogicalRect::from_size(logical_size).into();
                         self.partial_rendering_state.clear_cache();
+                        // yantrik #1664: this frame was not drawn from the last one's dirty
+                        // history, so the buffer a later SwappedBuffers frame draws into is
+                        // older than `prev_frame_dirty` says. Repaint all of it next time.
+                        self.prev_frame_dirty.set(LogicalRect::from_size(logical_size).into());
                     }
                     RepaintBufferType::ReusedBuffer => {
                         self.partial_rendering_state.apply_dirty_region(
@@ -1442,6 +1446,8 @@
                 // tracking to avoid unbounded growth of the partial rendering cache.
                 renderer.dirty_region = LogicalRect::from_size(logical_size).into();
                 software_renderer.partial_rendering_state.clear_cache();
+                // yantrik #1664: see `render`: the next SwappedBuffers frame repaints it all.
+                software_renderer.prev_frame_dirty.set(LogicalRect::from_size(logical_size).into());
             }
             RepaintBufferType::ReusedBuffer => {
                 software_renderer.partial_rendering_state.apply_dirty_region(
```
