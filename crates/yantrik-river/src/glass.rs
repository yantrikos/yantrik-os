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
}

impl Look {
    /// What the river and the trip are drawn with: nothing of this is used.
    pub const TODAY: Look = Look { water: 1.0, fade: 2.1, wave: 0.0, near: 0.022, wide: [0.0, 0.0] };
    /// The name in light: the sketch's three radii, a third of the water, broken, and gone before the lines of text.
    pub const NAME: Look = Look { water: 0.55, fade: 4.6, wave: 3.2, near: 0.016, wide: [0.08, 0.10] };

    /// `a` at 0 to `b` at 1.
    pub fn mix(a: Look, b: Look, f: f32) -> Look {
        let m = |x: f32, y: f32| x + (y - x) * f;
        Look { water: m(a.water, b.water), fade: m(a.fade, b.fade), wave: m(a.wave, b.wave), near: m(a.near, b.near), wide: [m(a.wide[0], b.wide[0]), m(a.wide[1], b.wide[1])] }
    }
}
