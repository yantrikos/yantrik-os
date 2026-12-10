//! The pictures on the wall, made by the OS's one thumbnail maker.
//!
//! The maker stays in `yantrik-bench` (`thumbs`), and this crate depends on it, rather than moving
//! it into `yantrik-image-core`: it brings its own limits, its cache keys and its atomic file
//! writes, the desktop already uses it as it is, and `yantrik-image-core` is a crate of
//! plain facts with no image decoder in it. What Photos adds is only the size it asks for.

use std::path::Path;

pub use yantrik_bench::thumbs::{Thumb, ThumbError};
use yantrik_bench::thumbs as maker;

/// The wall's picture: 256 px high, at most 768 px wide.
pub fn wall(cache: &Path, path: &Path) -> Result<Thumb, ThumbError> {
    maker::load_or_make_sized(cache, path, maker::WALL_MAX_WIDTH, maker::WALL_HEIGHT)
}

/// The back's preview: at most 640 px on a side.
pub fn preview(cache: &Path, path: &Path) -> Result<Thumb, ThumbError> {
    maker::load_or_make_sized(cache, path, 640, 640)
}

/// Keep the cache under `max_bytes`: the oldest pictures in it go first.
pub fn trim(cache: &Path, max_bytes: u64) -> std::io::Result<u64> {
    maker::trim(cache, max_bytes)
}
