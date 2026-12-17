# softbuffer for Wayland frames (#1785)

Upstream crate: softbuffer
Version: 0.4.8
Why vendored: Slint writes premultiplied ARGB pixels into softbuffer. Its Wayland allocator otherwise declares those pixels XRGB, which turns a transparent corner black. AppWindow opts in on its Slint UI thread before the first buffer. Keep that format on resize and leave the default and other backends unchanged. Remove when softbuffer and Slint expose an alpha surface together.

**Upstream tracking** · [#1785](https://github.com/yantrikos/yantrik-os/issues/1785) under [#1764](https://github.com/yantrikos/yantrik-os/issues/1764) · [softbuffer and Slint checklist](https://github.com/yantrikos/yantrik-os/pull/1787#upstream-tracking)

When upgrading either library, check for a supported premultiplied alpha surface on Wayland. Remove the thread opt-in and crate override once floating and restored Notes keep transparent corners on Pixman, including after resize, with ordinary clients still opaque.

The runtime source and licenses come from the locked crates.io release. Examples, benchmarks and their target entries are omitted. See commit 30ba0eeec for the import before the functional changes.

```diff
diff --git a/third_party/softbuffer/src/backends/wayland/buffer.rs b/third_party/softbuffer/src/backends/wayland/buffer.rs
index 49e641f67..c7d3eb315 100644
--- a/third_party/softbuffer/src/backends/wayland/buffer.rs
+++ b/third_party/softbuffer/src/backends/wayland/buffer.rs
@@ -80,4 +80,5 @@ pub(super) struct WaylandBuffer {
     released: Arc<AtomicBool>,
     pub age: u8,
+    format: wl_shm::Format,
 }

@@ -95,4 +96,7 @@ impl WaylandBuffer {
         let pool = shm.create_pool(tempfile.as_fd(), pool_size, qh, ());
         let released = Arc::new(AtomicBool::new(true));
+        let format = wl_shm::Format::Xrgb8888;
+        #[cfg(target_os = "linux")]
+        let format = if crate::WAYLAND_ALPHA.get() { wl_shm::Format::Argb8888 } else { format };
         let buffer = pool.create_buffer(
             0,
@@ -100,5 +104,5 @@ impl WaylandBuffer {
             height,
             width * 4,
-            wl_shm::Format::Xrgb8888,
+            format,
             qh,
             released.clone(),
@@ -116,4 +120,5 @@ impl WaylandBuffer {
             released,
             age: 0,
+            format,
         }
     }
@@ -140,5 +145,5 @@ impl WaylandBuffer {
                 height,
                 width * 4,
-                wl_shm::Format::Xrgb8888,
+                self.format,
                 &self.qh,
                 self.released.clone(),
diff --git a/third_party/softbuffer/src/lib.rs b/third_party/softbuffer/src/lib.rs
index 7923c3e2c..2ce5c054b 100644
--- a/third_party/softbuffer/src/lib.rs
+++ b/third_party/softbuffer/src/lib.rs
@@ -1,2 +1,3 @@
+// softbuffer 0.4.8, vendored from crates.io. See ../YANTRIK-PATCH.md for the Wayland changes.
 #![doc = include_str!("../README.md")]
 #![allow(clippy::needless_doctest_main)]
@@ -15,4 +16,17 @@ mod error;
 mod util;

+// Slint's software renderer supplies premultiplied ARGB. Other users still
+// get XRGB unless they explicitly opt in before allocating the first buffer.
+#[cfg(all(target_os = "linux", feature = "wayland"))]
+thread_local! {
+    static WAYLAND_ALPHA: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
+}
+
+/// Use premultiplied ARGB for new Wayland buffers on this UI thread.
+#[cfg(all(target_os = "linux", feature = "wayland"))]
+pub fn enable_wayland_alpha() {
+    WAYLAND_ALPHA.set(true);
+}
+
 use std::cell::Cell;
 use std::marker::PhantomData;
```
