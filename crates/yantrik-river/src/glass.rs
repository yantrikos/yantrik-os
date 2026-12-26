//! How a scene's light is gathered into a picture beyond the grains themselves (#1989): how much the water gives back and how
//! far, the waves in it, what a sharp grain lends to its glow, and the two wider glows the name stands in. Today's river and
//! the trip are [`Look::TODAY`], which is exactly what the drawing did before there was a choice.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// How much of the glow the water gives back (the river's 1).
    pub water: f32,
    /// How quickly the reflection goes with the depth: it is gone at `1 / fade` of the picture's height below the water.
    pub fade: f32,
    /// How far the waves shift the reflection, in pixels of the picture; 0 for a still, whole mirror.
    pub wave: f32,
    /// What a sharp grain gives to the glow round it, close by.
    pub near: f32,
    /// The wider glows, as parts of what the close one holds: about 16 and about 64 pixels across.
    pub wide: [f32; 2],
    /// What the night adds to the ground, in light, at the top of the picture and at the bottom: bluer than the river's own.
    pub ground: [[f32; 3]; 2],
    /// How much of the thin line where the water begins is drawn, 0 to 1 (see [`WATERLINE`]).
    pub line: f32,
}

/// The line at the water's edge, in what is shown (0 to 255 a colour) at its brightest, in the middle of the picture.
pub const WATERLINE: [f32; 3] = [22.0, 36.0, 60.0];

impl Look {
    /// What the river and the trip are drawn with: nothing of this is used.
    pub const TODAY: Look = Look { water: 1.0, fade: 2.1, wave: 0.0, near: 0.022, wide: [0.0, 0.0], ground: [[0.0; 3]; 2], line: 0.0 };
    /// The name in light: the sketch's three radii, a little of the water's glow (the mirror is drawn crisp, by grains), broken, and gone before the lines of text.
    pub const NAME: Look = Look { water: 0.16, fade: 4.6, wave: 3.2, near: 0.024, wide: [0.08, 0.10], ground: [[0.0001, 0.0009, 0.0027], [0.0021, 0.0047, 0.0141]], line: 1.0 };

    /// `a` at 0 to `b` at 1.
    pub fn mix(a: Look, b: Look, f: f32) -> Look {
        let m = |x: f32, y: f32| x + (y - x) * f;
        let g = |k: usize, i: usize| m(a.ground[k][i], b.ground[k][i]);
        Look {
            water: m(a.water, b.water),
            fade: m(a.fade, b.fade),
            wave: m(a.wave, b.wave),
            near: m(a.near, b.near),
            wide: [m(a.wide[0], b.wide[0]), m(a.wide[1], b.wide[1])],
            ground: [[g(0, 0), g(0, 1), g(0, 2)], [g(1, 0), g(1, 1), g(1, 2)]],
            line: m(a.line, b.line),
        }
    }
}
