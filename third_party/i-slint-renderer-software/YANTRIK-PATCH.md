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

## Uniform rounded clips (#1785)

Slint's full-buffer software path ignores the rounded part of a clip. Preserve damaged pixels outside a uniform arc only for the lifetime of that clip. This leaves the desktop visible under a shell frame and transparent pixels under an app. The line-by-line debug renderer is unchanged.

**Upstream tracking** · [#1785](https://github.com/yantrikos/yantrik-os/issues/1785) under [#1764](https://github.com/yantrikos/yantrik-os/issues/1764) · [Slint software renderer checklist](https://github.com/yantrikos/yantrik-os/pull/1787#upstream-tracking)

When upgrading Slint, run the four-corner, nested clip and embedded frame checks without the local clip diff. Remove the clip diff once all pass. Keep the separate #1664 repaint fix until its own regression passes.

```diff
diff --git a/third_party/i-slint-renderer-software/lib.rs b/third_party/i-slint-renderer-software/lib.rs
index 3e8aa0187..4389cb6c6 100644
--- a/third_party/i-slint-renderer-software/lib.rs
+++ b/third_party/i-slint-renderer-software/lib.rs
@@ -605,4 +605,6 @@ impl SoftwareRenderer {
             window_inner,
             RenderToBuffer {
+                corners: Vec::new(),
+                saved: Vec::new(),
                 buffer,
                 dirty_range_cache: Vec::new(),
@@ -1533,4 +1535,8 @@ fn prepare_scene(

 trait ProcessScene {
+    // The full-buffer renderer can preserve what was under a rounded clip.
+    fn save_corners(&mut self, _depth: usize, _rect: PhysicalRect, _radius: f32) {}
+    fn restore_corners(&mut self, _depth: usize) {}
+
     fn process_scene_texture(&mut self, geometry: PhysicalRect, texture: SceneTexture<'static>);
     fn process_target_texture(
@@ -1790,5 +1796,8 @@ fn process_rectangle_impl(
 }

-struct RenderToBuffer<'a, TargetPixelBuffer> {
+struct RenderToBuffer<'a, TargetPixelBuffer: target_pixel_buffer::TargetPixelBuffer> {
+    // State depth, first pixel, and index into the shared scratch buffer.
+    corners: Vec<(usize, PhysicalPoint, usize)>,
+    saved: Vec<TargetPixelBuffer::TargetPixel>,
     buffer: &'a mut TargetPixelBuffer,
     dirty_range_cache: Vec<core::ops::Range<i16>>,
@@ -1857,4 +1866,47 @@ impl<B: target_pixel_buffer::TargetPixelBuffer> RenderToBuffer<'_, B> {

 impl<B: target_pixel_buffer::TargetPixelBuffer> ProcessScene for RenderToBuffer<'_, B> {
+    // #1785: preserve the pixels outside the arc while drawing the children.
+    // Only touch damaged spans. This works both over a transparent Wayland
+    // surface and over content already painted by the shell, including paths.
+    fn save_corners(&mut self, depth: usize, rect: PhysicalRect, radius: f32) {
+        let r = radius.min(rect.width().min(rect.height()) as f32 * 0.5);
+        for y in 0..r as i16 {
+            let dy = r - (y as f32 + 0.5);
+            let n = (r - (r * r - dy * dy).sqrt()).round() as i16;
+            if n == 0 {
+                break;
+            }
+            for row in [rect.min_y() + y, rect.max_y() - 1 - y] {
+                region_line_ranges(&self.dirty_region, row, &mut self.dirty_range_cache);
+                for range in &self.dirty_range_cache {
+                    for x in [rect.min_x(), rect.max_x() - n] {
+                        let start = x.max(range.start);
+                        let end = (x + n).min(range.end);
+                        if start < end {
+                            let pos = PhysicalPoint::new(start, row);
+                            self.corners.push((depth, pos, self.saved.len()));
+                            let line = self.buffer.line_slice(row as usize);
+                            self.saved.extend_from_slice(&line[start as usize..end as usize]);
+                        }
+                    }
+                }
+            }
+        }
+    }
+
+    fn restore_corners(&mut self, depth: usize) {
+        while let Some(&(level, pos, offset)) = self.corners.last() {
+            if level != depth {
+                break;
+            }
+            let pixels = &self.saved[offset..];
+            let x = pos.x as usize;
+            self.buffer.line_slice(pos.y as usize)[x..x + pixels.len()].copy_from_slice(pixels);
+            self.saved.truncate(offset);
+            self.corners.pop();
+        }
+    }
+
+
     fn process_scene_texture(&mut self, geometry: PhysicalRect, texture: SceneTexture<'static>) {
         self.process_texture_impl(geometry, texture);
@@ -3104,5 +3156,5 @@ impl<T: ProcessScene> i_slint_core::item_rendering::ItemRenderer for SceneBuilde
         &mut self,
         other: LogicalRect,
-        _radius: LogicalBorderRadius,
+        radius: LogicalBorderRadius,
         _border_width: LogicalLength,
     ) -> bool {
@@ -3110,4 +3162,11 @@ impl<T: ProcessScene> i_slint_core::item_rendering::ItemRenderer for SceneBuilde
             Some(r) => {
                 self.current_state.clip = r;
+                if let Some(radius) = (radius.cast() * self.scale_factor).as_uniform() {
+                    if radius > 0. {
+                        let rect = (other.translate(self.current_state.offset.to_vector()).cast()
+                            * self.scale_factor).round().cast().transformed(self.rotation);
+                        self.processor.save_corners(self.state_stack.len(), rect, radius);
+                    }
+                }
                 true
             }
@@ -3117,5 +3176,5 @@ impl<T: ProcessScene> i_slint_core::item_rendering::ItemRenderer for SceneBuilde
             }
         }
-        // TODO: handle radius and border
+        // TODO: non-uniform radii and borders
     }

@@ -3151,4 +3210,5 @@ impl<T: ProcessScene> i_slint_core::item_rendering::ItemRenderer for SceneBuilde

     fn restore_state(&mut self) {
+        self.processor.restore_corners(self.state_stack.len());
         self.current_state = self.state_stack.pop().unwrap();
     }
```
