//! How one full-window picture is handed to Slint (#2004). The way a picture is wrapped decides which loop the software
//! renderer runs over its pixels (`draw_texture_line` in `i-slint-renderer-software/draw_functions.rs`), so it is chosen
//! here, once, for the river, the trip and the installer's light.
//!
//! Pure functions on bytes: no window, no clock.

use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

/// True when every pixel's alpha is 255 (`rgba` is 4 bytes a pixel).
fn is_opaque(rgba: &[u8]) -> bool {
    rgba.chunks_exact(4).all(|p| p[3] == 255)
}

/// A picture made ready on any thread, and made an `Image` on the UI thread (an `Image` is not `Send`, its buffer is).
pub enum Prepared {
    /// Every alpha was 255: kept as 3 bytes a pixel.
    Opaque(SharedPixelBuffer<Rgb8Pixel>),
    /// Anything else, as it was.
    Straight(SharedPixelBuffer<Rgba8Pixel>),
}

/// The cheapest way that draws the same pixels as `Image::from_rgba8`, whatever the picture: an opaque one loses its alpha
/// (the renderer then stores each pixel instead of blending it, `Rgb` in `fetch_blend_pixel`), any other stays as it is.
/// Two passes over `rgba` (`w` x `h`, 4 bytes a pixel) for an opaque picture: one to see that it is opaque, one to copy it
/// without the alpha; that was faster here than one pass that copies and checks together. One copy for any other.
///
/// # Panics
/// When `rgba.len()` is not `w * h * 4`: a wrong length must not give a black picture without a word.
pub fn prepare(rgba: &[u8], w: u32, h: u32) -> Prepared {
    assert_eq!(rgba.len(), w as usize * h as usize * 4, "a {w} x {h} picture is {} bytes of RGBA", w as usize * h as usize * 4);
    if !is_opaque(rgba) {
        return Prepared::Straight(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, w, h));
    }
    let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(w, h);
    for (to, from) in buffer.make_mut_slice().iter_mut().zip(rgba.chunks_exact(4)) {
        *to = Rgb8Pixel { r: from[0], g: from[1], b: from[2] };
    }
    Prepared::Opaque(buffer)
}

impl Prepared {
    pub fn into_image(self) -> Image {
        match self {
            Prepared::Opaque(b) => Image::from_rgb8(b),
            Prepared::Straight(b) => Image::from_rgba8(b),
        }
    }
}

/// [`prepare`] and [`Prepared::into_image`], for a caller already on the UI thread.
pub fn hand_over(rgba: &[u8], w: u32, h: u32) -> Image {
    prepare(rgba, w, h).into_image()
}
