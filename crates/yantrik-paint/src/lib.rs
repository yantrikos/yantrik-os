//! How one full-window picture is handed to Slint (#2004). The way a picture is wrapped decides which loop the
//! software renderer runs over its pixels (`draw_texture_line` in `i-slint-renderer-software/draw_functions.rs`), so it
//! is chosen here, once, for the river, the trip and the installer's light.
//!
//! Pure functions on bytes: no window, no clock.

use slint::{Image, Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

/// The ways a picture can be handed over; [`image`] makes one of each from the same bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// `Image::from_rgba8`: straight alpha, every pixel premultiplied and blended.
    Straight,
    /// `Image::from_rgba8_premultiplied`: every pixel blended.
    Premultiplied,
    /// `Image::from_rgb8`: no alpha, every pixel stored as it is. Only for a picture that is opaque.
    Opaque,
}

/// True when every pixel's alpha is 255 (`rgba` is 4 bytes a pixel).
pub fn is_opaque(rgba: &[u8]) -> bool {
    rgba.chunks_exact(4).all(|p| p[3] == 255)
}

/// The same pixels without their alpha: 3 bytes a pixel.
pub fn drop_alpha(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
}

/// The same pixels with their colour multiplied by their alpha, as Slint's own premultiplication does.
pub fn premultiply(rgba: &[u8]) -> Vec<u8> {
    let by = |c: u8, a: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
    rgba.chunks_exact(4).flat_map(|p| [by(p[0], p[3]), by(p[1], p[3]), by(p[2], p[3]), p[3]]).collect()
}

/// The picture `rgba` (`w` x `h`, straight alpha) wrapped in `way`. `Way::Opaque` drops the alpha: use it only when
/// [`is_opaque`] says it is the same picture.
pub fn image(rgba: &[u8], w: u32, h: u32, way: Way) -> Image {
    match way {
        Way::Straight => Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, w, h)),
        Way::Premultiplied => Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&premultiply(rgba), w, h)),
        Way::Opaque => Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&drop_alpha(rgba), w, h)),
    }
}

/// A picture made ready on any thread, and made an `Image` on the UI thread (an `Image` is not `Send`, its buffer is).
pub enum Prepared {
    /// Every alpha was 255: kept as 3 bytes a pixel.
    Opaque(SharedPixelBuffer<Rgb8Pixel>),
    /// Anything else, as it was.
    Straight(SharedPixelBuffer<Rgba8Pixel>),
}

/// The cheapest way that draws the same pixels as `Way::Straight`, whatever the picture: an opaque one loses its alpha
/// (the renderer then stores each pixel instead of blending it, `Rgb` in `fetch_blend_pixel`), any other stays as it is.
/// One pass over `rgba` (`w` x `h`, 4 bytes a pixel) either way.
pub fn prepare(rgba: &[u8], w: u32, h: u32) -> Prepared {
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

#[cfg(test)]
mod tests;
