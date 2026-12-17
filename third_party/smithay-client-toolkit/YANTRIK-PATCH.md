# smithay-client-toolkit for Wayland frames (#1785)

Upstream crate: smithay-client-toolkit
Version: 0.19.2
Why vendored: The winit API omits xdg edge and region tiling states. Keep a weak lookup of the last acknowledged configure on the dispatch thread. Expose the surface's own compositor for wl_region creation. No extra connection or dispatch loop. Remove when winit exposes the state and input region APIs.

**Upstream tracking** · [#1785](https://github.com/yantrikos/yantrik-os/issues/1785) under [#1764](https://github.com/yantrikos/yantrik-os/issues/1764) · [winit and SCTK checklist](https://github.com/yantrikos/yantrik-os/pull/1787#upstream-tracking)

When upgrading winit, check for acknowledged edge and region tile state and a public way to set the input region. Remove the lookup, compositor accessor and crate override once snap, restore, corner click-through and resize pass through those APIs.

The runtime source and licenses come from the locked crates.io release. Examples, benchmarks and their target entries are omitted. See commit 30ba0eeec for the import before the functional changes.

```diff
diff --git a/third_party/smithay-client-toolkit/Cargo.toml b/third_party/smithay-client-toolkit/Cargo.toml
index 062792caf..4e1320f9b 100644
--- a/third_party/smithay-client-toolkit/Cargo.toml
+++ b/third_party/smithay-client-toolkit/Cargo.toml
@@ -154,4 +154,5 @@ optional = true

 [features]
+frame-state = ["wayland-backend/client_system"]
 calloop = [
     "dep:calloop",
diff --git a/third_party/smithay-client-toolkit/src/compositor.rs b/third_party/smithay-client-toolkit/src/compositor.rs
index a8bfd8224..30437321f 100644
--- a/third_party/smithay-client-toolkit/src/compositor.rs
+++ b/third_party/smithay-client-toolkit/src/compositor.rs
@@ -119,5 +119,7 @@ impl CompositorState {
         D: Dispatch<wl_surface::WlSurface, SurfaceData> + 'static,
     {
-        self.create_surface_with_data(qh, Default::default())
+        let mut data = SurfaceData::default();
+        data.compositor = Some(self.clone());
+        self.create_surface_with_data(qh, data)
     }

@@ -138,4 +140,6 @@ impl CompositorState {
 #[derive(Debug)]
 pub struct SurfaceData {
+    /// Compositor for creating input regions on this surface's connection.
+    pub compositor: Option<CompositorState>,
     /// The scale factor of the output with the highest scale factor.
     pub(crate) scale_factor: AtomicI32,
@@ -155,4 +159,5 @@ impl SurfaceData {
         Self {
             scale_factor: AtomicI32::new(scale_factor),
+            compositor: None,
             parent_surface,
             inner: Default::default(),
diff --git a/third_party/smithay-client-toolkit/src/lib.rs b/third_party/smithay-client-toolkit/src/lib.rs
index 2e02d0904..1134e1006 100644
--- a/third_party/smithay-client-toolkit/src/lib.rs
+++ b/third_party/smithay-client-toolkit/src/lib.rs
@@ -1,2 +1,3 @@
+// smithay-client-toolkit 0.19.2, vendored from crates.io. See ../YANTRIK-PATCH.md for the Wayland changes.
 #![cfg_attr(docsrs, feature(doc_auto_cfg))]
 #![warn(
diff --git a/third_party/smithay-client-toolkit/src/shell/xdg/window/inner.rs b/third_party/smithay-client-toolkit/src/shell/xdg/window/inner.rs
index ed2f4d13f..7b76aac28 100644
--- a/third_party/smithay-client-toolkit/src/shell/xdg/window/inner.rs
+++ b/third_party/smithay-client-toolkit/src/shell/xdg/window/inner.rs
@@ -77,4 +77,6 @@ where

                     let configure = { window.0.pending_configure.lock().unwrap().clone() };
+                    #[cfg(feature = "frame-state")]
+                    window.remember_configure(&configure);
                     WindowHandler::configure(data, conn, qh, &window, configure, serial);
                 }
diff --git a/third_party/smithay-client-toolkit/src/shell/xdg/window/mod.rs b/third_party/smithay-client-toolkit/src/shell/xdg/window/mod.rs
index 31eda58b5..32eea0fe6 100644
--- a/third_party/smithay-client-toolkit/src/shell/xdg/window/mod.rs
+++ b/third_party/smithay-client-toolkit/src/shell/xdg/window/mod.rs
@@ -24,4 +24,11 @@ use super::XdgSurface;
 pub(super) mod inner;

+#[cfg(feature = "frame-state")]
+thread_local! {
+    // Only the last acknowledged state, never a half-received configure.
+    static FRAMES: std::cell::RefCell<std::collections::HashMap<usize, (Weak<WindowInner>, WindowConfigure)>> =
+        std::cell::RefCell::new(std::collections::HashMap::new());
+}
+
 /// Handler for toplevel operations on a [`Window`].
 pub trait WindowHandler: Sized {
@@ -187,4 +194,25 @@ pub struct Window(pub(super) Arc<WindowInner>);

 impl Window {
+    #[cfg(feature = "frame-state")]
+    fn remember_configure(&self, configure: &WindowConfigure) {
+        use wayland_client::Proxy;
+        let id = self.wl_surface().id().as_ptr() as usize;
+        FRAMES.with(|frames| {
+            let mut frames = frames.borrow_mut();
+            frames.retain(|_, (window, _)| window.strong_count() != 0);
+            frames.insert(id, (Arc::downgrade(&self.0), configure.clone()));
+        });
+    }
+
+    /// The configured toplevel for a live wl_surface handle on the dispatch thread.
+    #[cfg(feature = "frame-state")]
+    pub fn configured(surface: usize) -> Option<(Self, WindowConfigure)> {
+        FRAMES.with(|frames| {
+            let frames = frames.borrow();
+            let (weak, configure) = frames.get(&surface)?;
+            Some((Window(weak.upgrade()?), configure.clone()))
+        })
+    }
+
     pub fn from_xdg_toplevel(toplevel: &xdg_toplevel::XdgToplevel) -> Option<Window> {
         toplevel.data::<WindowData>().and_then(|data| data.0.upgrade()).map(Window)
```
