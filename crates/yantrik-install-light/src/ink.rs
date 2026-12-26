//! The colour of the words on the light (#1989, round 4). The picture is always dark, so the words on it are always light, whatever
//! the theme is: the theme's own text colour is dark in the light theme and cannot be read on the picture. The test measures the
//! brightest ground behind the lines and holds each colour to 4.5 to 1 on it, once for all three themes since the words do not
//! take the theme's colour at all while the light is on.

/// The title, the percentage and the countdown.
pub const INK: [u8; 3] = [0xf4, 0xf7, 0xfb];
/// The line under the title, and the advice about the medium.
pub const INK_DIM: [u8; 3] = [0xd2, 0xdb, 0xe6];
/// What the installer has to say that the person must read (the amber of the plain screen, in light).
pub const INK_NOTE: [u8; 3] = [0xff, 0xdc, 0xa4];

/// The relative luminance of an sRGB colour, 0 to 1 (WCAG).
pub fn luminance(c: [u8; 3]) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// The contrast of two colours, 1 to 21 (WCAG).
pub fn contrast(a: [u8; 3], b: [u8; 3]) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// `#rrggbb`, as the screen's file spells it.
pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

#[cfg(test)]
mod tests;
