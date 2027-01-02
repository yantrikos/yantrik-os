//! A slide's pictures, read in a job: a file the person chose, or their wallpaper. Each comes
//! back cut to the shape it is drawn in and no larger than that needs, so a deck of photographs
//! is not a deck of camera files in memory.
//!
//! Under the words of a title or a statement the picture is darkened exactly as far as the words
//! need ([`dimmed`]): a bright pixel is brought down to what 4.5 to 1 allows, a dark one is left
//! as it is, so the picture keeps its depth.

use std::io::Read as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::Path;

use image::{DynamicImage, ImageDecoder as _, ImageReader, RgbImage};
use slint::{Rgb8Pixel, SharedPixelBuffer};

use crate::contrast::light;
use crate::deck::Rgb;

pub type Pixels = SharedPixelBuffer<Rgb8Pixel>;

/// The largest file read, and the widest or tallest picture decoded: an 8K photograph fits.
const MOST_BYTES: u64 = 64 * 1024 * 1024;
const MOST_SIDE: u32 = 16_384;
/// What one picture may take while it is decoded.
const MOST_MEMORY: u64 = 768 * 1024 * 1024;

/// The space beside the text is 460 by 540 of the page's 960 by 540.
const BESIDE: (u32, u32) = (690, 810);
/// The whole page.
const WHOLE: (u32, u32) = (1600, 900);

/// The person's wallpaper, as the slides use it.
#[derive(Clone)]
pub struct Wallpaper {
    /// Beside text, as it is.
    pub beside: Pixels,
    /// Under words, darkened.
    pub under: Pixels,
}

/// The wallpapers the system ships, by the name the settings file holds. The app is another
/// process than the shell, so it carries them too.
fn shipped(name: &str) -> Option<&'static [u8]> {
    macro_rules! file {
        ($name:literal) => {
            Some(include_bytes!(concat!("../../../../crates/yantrik-ui-slint/ui/wallpapers/", $name)) as &[u8])
        };
    }
    match name {
        "lake" => file!("lake.jpg"),
        "serenity" => file!("serenity.png"),
        "first-light" => file!("first-light/first-light-1280x800.png"),
        "nightfall" => file!("nightfall.png"),
        "aurora" => file!("aurora.png"),
        "sunset" => file!("sunset.png"),
        "ocean" => file!("ocean.png"),
        "nebula" => file!("nebula.png"),
        _ => None,
    }
}

/// The wallpaper the settings file names: a shipped one's name, a file, or nothing for a plain
/// colour. A new install's is the lake.
pub fn chosen_wallpaper() -> String {
    let text = std::fs::read_to_string(yantrik_app::theme::settings_path()).unwrap_or_default();
    wallpaper_in(&text)
}

fn wallpaper_in(settings: &str) -> String {
    settings
        .lines()
        .find_map(|l| l.trim_end().strip_prefix("wallpaper:"))
        .map_or_else(|| "lake".into(), |v| v.trim().trim_matches('"').trim_matches('\'').to_string())
}

/// The wallpaper called `name`, for words of light `words` or brighter. From a job.
pub fn wallpaper(name: &str, words: Rgb) -> Result<Wallpaper, String> {
    let picture = match shipped(name) {
        Some(bytes) => decoded(bytes)?,
        None if name.is_empty() => return Err("there is no wallpaper, only a colour".into()),
        None => decoded(&read(Path::new(name))?)?,
    };
    let mut under = cut(&picture, WHOLE);
    dimmed(&mut under, words);
    Ok(Wallpaper { beside: pixels(&cut(&picture, BESIDE)), under: pixels(&under) })
}

/// The picture at `path`, for the space beside the text. From a job.
pub fn beside(path: &Path) -> Result<Pixels, String> {
    Ok(pixels(&cut(&decoded(&read(path)?)?, BESIDE)))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    if !path.is_absolute() {
        return Err("its path is not absolute".into());
    }
    // Opened without waiting, and asked what it is once it is open: a pipe never holds the job.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| format!("it could not be opened ({})", e.kind()))?;
    let meta = file.metadata().map_err(|e| format!("it could not be read ({})", e.kind()))?;
    if !meta.is_file() {
        return Err("it is not a file".into());
    }
    if meta.len() > MOST_BYTES {
        return Err("it is too large".into());
    }
    let mut bytes = Vec::new();
    file.take(MOST_BYTES).read_to_end(&mut bytes).map_err(|e| format!("it could not be read ({})", e.kind()))?;
    Ok(bytes)
}

fn decoded(bytes: &[u8]) -> Result<DynamicImage, String> {
    let unreadable = |_| "it is not a PNG or JPEG picture that can be read".to_string();
    let mut reader = ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().map_err(|e| unreadable(e.into()))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MOST_SIDE);
    limits.max_image_height = Some(MOST_SIDE);
    limits.max_alloc = Some(MOST_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    // A telephone writes which way up it was held beside the pixels.
    let way_up = decoder.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut picture = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    picture.apply_orientation(way_up);
    Ok(picture)
}

/// The middle of `picture` in the shape of `(w, h)`, no larger than that.
fn cut(picture: &DynamicImage, (w, h): (u32, u32)) -> RgbImage {
    let (pw, ph) = (picture.width().max(1), picture.height().max(1));
    let scale = (f64::from(pw) / f64::from(w)).min(f64::from(ph) / f64::from(h));
    let (cw, ch) = (((f64::from(w) * scale) as u32).clamp(1, pw), ((f64::from(h) * scale) as u32).clamp(1, ph));
    let part = picture.crop_imm((pw - cw) / 2, (ph - ch) / 2, cw, ch);
    let part = if cw > w { part.resize_exact(w, h, image::imageops::FilterType::Triangle) } else { part };
    part.into_rgb8()
}

fn pixels(picture: &RgbImage) -> Pixels {
    Pixels::clone_from_slice(picture.as_raw(), picture.width(), picture.height())
}

/// The most light a ground may have under words of this colour, at 4.5 to 1. A hair less, for the
/// rounding to whole channels.
fn most_light(words: Rgb) -> f64 {
    (light(words) + 0.05) / 4.5 - 0.05 - 0.004
}

/// Brings every pixel's light under what `words` need. The curve is straight where the picture is
/// dark and bends as it nears the limit, so it has no edge where the darkening begins.
fn dimmed(picture: &mut RgbImage, words: Rgb) {
    let most = most_light(words);
    for p in picture.pixels_mut() {
        let was = light((p[0], p[1], p[2]));
        if was <= 0.0 {
            continue;
        }
        let keep = most * (1.0 - (-was / most).exp()) / was;
        // The channels are on a curve of their own; this is its slope near enough to keep hues,
        // and the second look below holds the limit itself.
        let by = keep.powf(1.0 / 2.4);
        let mut shade = p.0.map(|c| (f64::from(c) * by) as u8);
        while light((shade[0], shade[1], shade[2])) > most {
            shade = shade.map(|c| c.saturating_sub(1 + c / 64));
        }
        p.0 = shade;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contrast::ratio;
    use crate::deck::THEMES;

    fn least(picture: &Pixels, words: Rgb) -> f64 {
        picture.as_slice().iter().map(|p| ratio(words, (p.r, p.g, p.b))).fold(f64::MAX, f64::min)
    }

    /// Every shipped wallpaper, and one of pure white, under the words of the theme that draws on
    /// it: no pixel leaves them under 4.5 to 1.
    #[test]
    fn words_on_every_wallpaper_can_be_read_at_its_brightest_pixel() {
        let theme = THEMES.iter().find(|t| t.picture).unwrap();
        for name in ["lake", "serenity", "first-light", "nightfall", "aurora", "sunset", "ocean", "nebula"] {
            let w = wallpaper(name, theme.cover.second).unwrap();
            let (first, second) = (least(&w.under, theme.cover.words), least(&w.under, theme.cover.second));
            println!("{name}: words {first:.2}, second words {second:.2} to 1 at the brightest pixel");
            assert!(first >= 4.5 && second >= 4.5, "{name}: {first:.2}, {second:.2}");
        }
        let mut white = RgbImage::from_pixel(8, 8, image::Rgb([255; 3]));
        dimmed(&mut white, theme.cover.second);
        assert!(least(&pixels(&white), theme.cover.second) >= 4.5);
        let mut black = RgbImage::from_pixel(8, 8, image::Rgb([6, 8, 20]));
        dimmed(&mut black, theme.cover.second);
        assert!(black.get_pixel(0, 0)[2] >= 18, "a dark pixel is left nearly as it is");
    }

    #[test]
    fn the_settings_file_says_which_wallpaper() {
        assert_eq!(wallpaper_in("theme: dusk\nwallpaper: \"ocean\"\n"), "ocean");
        assert_eq!(wallpaper_in("wallpaper: '/home/p/My lake.jpg'\n"), "/home/p/My lake.jpg");
        assert_eq!(wallpaper_in("wallpaper: ''\n"), "", "a plain colour");
        assert_eq!(wallpaper_in(""), "lake", "a new install's");
    }

    #[test]
    fn what_is_not_a_picture_is_refused_in_words() {
        let dir = crate::tests::scratch("pictures");
        let not = dir.join("not.png");
        std::fs::write(&not, "words").unwrap();
        assert!(beside(&not).unwrap_err().contains("PNG or JPEG"));
        assert!(beside(&dir).unwrap_err().contains("not a file"));
        assert!(beside(&dir.join("gone.png")).unwrap_err().contains("could not be opened"));
        assert!(beside(Path::new("here.png")).unwrap_err().contains("not absolute"));
    }

    #[test]
    fn a_picture_is_cut_from_its_middle_and_never_made_larger() {
        let tall = DynamicImage::new_rgb8(100, 400);
        let part = cut(&tall, BESIDE);
        assert_eq!((part.width(), part.height()), (100, 117));
        let wide = DynamicImage::new_rgb8(4000, 1000);
        assert_eq!(cut(&wide, BESIDE).dimensions(), BESIDE);
    }
}
