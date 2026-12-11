//! Where a picture came from, said in one plain line. A pure function of the path and what the
//! file's EXIF says about the camera.

use std::path::{Component, Path};

/// The folders that decide the words.
#[derive(Debug, Clone, Default)]
pub struct Places {
    pub downloads: Vec<std::path::PathBuf>,
    /// Studio's output folder(s).
    pub studio: Vec<std::path::PathBuf>,
}

/// "A screenshot", "From Downloads", "Made in Studio", "From the camera (Make Model)", else
/// "From <folder>". The first that applies, in that order. `camera` is the make and model as
/// `yantrik_image_core::read_info` gives them (empty when the file names none).
pub fn source_words(path: &Path, camera: &str, places: &Places) -> String {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let in_screenshots = path
        .parent()
        .map(|p| p.components().any(|c| matches!(c, Component::Normal(n) if n.to_string_lossy().to_lowercase().starts_with("screenshot"))))
        .unwrap_or(false);
    if name.contains("screenshot") || name.contains("screen shot") || in_screenshots {
        return "A screenshot".into();
    }
    if places.downloads.iter().any(|d| path.starts_with(d)) {
        return "From Downloads".into();
    }
    if places.studio.iter().any(|s| path.starts_with(s)) {
        return "Made in Studio".into();
    }
    let camera = camera.trim();
    if !camera.is_empty() {
        return format!("From the camera ({camera})");
    }
    let folder = path
        .parent()
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "this machine".into());
    format!("From {folder}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn places() -> Places {
        Places { downloads: vec![PathBuf::from("/h/Downloads")], studio: vec![PathBuf::from("/h/Pictures/Studio")] }
    }

    #[test]
    fn each_source_in_its_order() {
        let p = places();
        let w = |path: &str, cam: &str| source_words(Path::new(path), cam, &p);
        assert_eq!(w("/h/Pictures/Screenshot 2026-12-10 at 14.02.png", ""), "A screenshot");
        assert_eq!(w("/h/Pictures/Screenshots/a.png", "Canon X"), "A screenshot", "a folder of screenshots");
        assert_eq!(w("/h/Downloads/cat.jpg", ""), "From Downloads");
        assert_eq!(w("/h/Downloads/screenshot.png", ""), "A screenshot", "screenshot first");
        assert_eq!(w("/h/Pictures/Studio/2026-12-10/a.png", ""), "Made in Studio");
        assert_eq!(w("/h/Pictures/trip/a.jpg", "Canon EOS R5"), "From the camera (Canon EOS R5)");
        assert_eq!(w("/h/Pictures/trip/a.jpg", ""), "From trip");
        assert_eq!(w("/a.jpg", ""), "From this machine");
    }
}
