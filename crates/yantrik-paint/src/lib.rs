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
    todo!("{}", rgba.len())
}

/// The same pixels without their alpha: 3 bytes a pixel.
pub fn drop_alpha(rgba: &[u8]) -> Vec<u8> {
    todo!("{}", rgba.len())
}

/// The same pixels with their colour multiplied by their alpha, as Slint's own premultiplication does.
pub fn premultiply(rgba: &[u8]) -> Vec<u8> {
    todo!("{}", rgba.len())
}

/// The picture `rgba` (`w` x `h`, straight alpha) wrapped in `way`. `Way::Opaque` drops the alpha: use it only when
/// [`is_opaque`] says it is the same picture.
pub fn image(rgba: &[u8], w: u32, h: u32, way: Way) -> Image {
    todo!("{} {w} {h} {way:?}", rgba.len())
}

/// The cheapest way that draws the same pixels as `Way::Straight`, whatever the picture.
pub fn hand_over(rgba: &[u8], w: u32, h: u32) -> Image {
    todo!("{} {w} {h}", rgba.len())
}

#[allow(dead_code)]
fn _types(_: SharedPixelBuffer<Rgb8Pixel>, _: SharedPixelBuffer<Rgba8Pixel>) {}

#[cfg(test)]
mod tests;
