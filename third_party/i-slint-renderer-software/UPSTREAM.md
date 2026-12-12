# Ready to file (not filed): slint-ui/slint, software renderer

**Title:** Software renderer: `prev_frame_dirty` is stale after a `NewBuffer` frame, so the next `SwappedBuffers` frame leaves stale regions

**Version:** 1.17.1 (`i-slint-renderer-software`, `lib.rs`; in both `render` and `render_by_line`). Seen through `i-slint-backend-winit` + softbuffer on Wayland (two shm buffers; `buffer_mut().age()` is 0, 0, then 2, 1, 2, ...).

**What happens.** With `RepaintBufferType::SwappedBuffers`, a frame repaints `dirty(this frame) + prev_frame_dirty`, where `prev_frame_dirty` should be everything drawn into the *other* buffer since this buffer was last drawn. A `NewBuffer` frame (the first two frames of a Wayland softbuffer surface, after `occluded`, after a resize) repaints the whole window but leaves `prev_frame_dirty` as the last `SwappedBuffers` frame stored it (empty at start-up). The next `SwappedBuffers` frame draws into the buffer that is older than that full repaint and repaints only its own damage plus the stale `prev_frame_dirty`. Whatever changed between the two buffers outside those regions stays stale in that buffer, and it is shown every second frame.

**Observed.** A window whose widgets appear after the first frame (an input bar, icons, a dock) shows, whenever a small region repaints, two alternating pictures: one whole, one with those widgets missing.

**Expected.** After a `NewBuffer` frame, the next `SwappedBuffers` frame repaints the whole window.

**Fix (6 lines).** In the `NewBuffer` arm of `render` and of `render_by_line`, after `clear_cache()`:

```rust
prev_frame_dirty.set(LogicalRect::from_size(logical_size).into());
```

The diff is in `YANTRIK-PATCH.md`.

**Not measured.** From reading the code and a screen capture on a software-rendered Wayland session; there is no minimal reproduction program yet.
