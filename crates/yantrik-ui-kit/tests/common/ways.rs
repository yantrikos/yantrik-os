//! The other ways a picture can be handed to Slint, to compare with `yantrik_ui_kit::picture`: for the tests and the
//! measuring program only (`#[path]`-included by both), so they are not part of the kit.
#![allow(dead_code)]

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

/// The same pixels without their alpha: 3 bytes a pixel.
pub fn drop_alpha(rgba: &[u8]) -> Vec<u8> {
    rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
}

/// The same pixels with their colour multiplied by their alpha, as Slint's own premultiplication does.
pub fn premultiply(rgba: &[u8]) -> Vec<u8> {
    let by = |c: u8, a: u8| ((c as u32 * a as u32 + 127) / 255) as u8;
    rgba.chunks_exact(4).flat_map(|p| [by(p[0], p[3]), by(p[1], p[3]), by(p[2], p[3]), p[3]]).collect()
}

/// The picture `rgba` (`w` x `h`, straight alpha) wrapped in `way`. `Way::Opaque` drops the alpha: use it only for a picture
/// whose every alpha is 255.
pub fn image(rgba: &[u8], w: u32, h: u32, way: Way) -> Image {
    match way {
        Way::Straight => Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba, w, h)),
        Way::Premultiplied => Image::from_rgba8_premultiplied(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&premultiply(rgba), w, h)),
        Way::Opaque => Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&drop_alpha(rgba), w, h)),
    }
}
