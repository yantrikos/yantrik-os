//! The text engine's part: shape a word, draw its glyphs' outlines into a cover.

use crate::{choose, lighten, Cover, FINE};
use parley::{FontContext, FontFamily, LayoutContext, PositionedLayoutItem, StyleProperty};
use swash::scale::{image::Content, Render, ScaleContext, Source};
use swash::zeno::{Format, Vector};
use swash::FontRef;

const INTER: &[u8] = include_bytes!("../../yantrik-design-tokens/slint/fonts/Inter-Regular.ttf");
/// The design tokens' own font first, the system's after it.
const FAMILIES: &str = "Inter, system-ui, sans-serif";

pub struct Shaper {
    fonts: FontContext,
    layouts: LayoutContext<()>,
    scale: ScaleContext,
}

impl Default for Shaper {
    fn default() -> Self {
        Shaper::new()
    }
}

struct Ink {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    data: Vec<u8>,
}

impl Shaper {
    pub fn new() -> Shaper {
        let mut fonts = FontContext::new();
        fonts.collection.register_fonts(parley::fontique::Blob::from(INTER.to_vec()), None);
        Shaper { fonts, layouts: LayoutContext::new(), scale: ScaleContext::new() }
    }

    /// The name as a cover for a picture `w` by `h` pixels; `None` when a letter has no glyph in any font.
    pub fn cover(&mut self, typed: &str, w: usize, h: usize) -> Option<Cover> {
        let (word, size) = choose(typed, w as f32, h as f32, &mut |t, s| self.measure(t, s))?;
        let (ink, ..) = self.draw(&word, size * FINE)?;
        let mut c = tight(ink, w as f32 * FINE)?;
        c.rtl = crate::rtl(&word);
        c.data = lighten(&c.data, c.w, c.h, size * FINE);
        Some(c)
    }

    fn measure(&mut self, text: &str, size: f32) -> Option<(f32, f32)> {
        let (ink, ..) = self.draw(text, size * FINE)?;
        let c = tight(ink, 0.0)?;
        Some((c.w as f32 / FINE, c.h as f32 / FINE))
    }

    /// The glyphs of `text` at `size` pixels, drawn; `None` for a glyph that is missing (the font's .notdef is id 0).
    fn draw(&mut self, text: &str, size: f32) -> Option<(Vec<Ink>, ())> {
        let mut b = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, true);
        b.push_default(StyleProperty::FontSize(size));
        b.push_default(FontFamily::Source(FAMILIES.into()));
        let mut layout = b.build(text);
        layout.break_all_lines(None);
        let mut out = Vec::new();
        for line in layout.lines() {
            for item in line.items() {
                let PositionedLayoutItem::GlyphRun(run) = item else { continue };
                let r = run.run();
                let font = r.font();
                let font_ref = FontRef::from_index(font.data.as_ref(), font.index as usize)?;
                let mut scaler = self.scale.builder(font_ref).size(r.font_size()).hint(false).normalized_coords(r.normalized_coords()).build();
                for g in run.positioned_glyphs() {
                    if g.id == 0 {
                        return None;
                    }
                    let (gx, gy) = (g.x.floor(), g.y.round());
                    let image = Render::new(&[Source::Outline]).format(Format::Alpha).offset(Vector::new(g.x - gx, 0.0)).render(&mut scaler, g.id as u16);
                    // A glyph with no outline (a space) has nothing to draw, and is not a missing one.
                    let Some(image) = image else { continue };
                    if image.content != Content::Mask || image.placement.width == 0 {
                        continue;
                    }
                    let p = image.placement;
                    out.push(Ink { x: gx as i32 + p.left, y: gy as i32 - p.top, w: p.width as usize, h: p.height as usize, data: image.data });
                }
            }
        }
        Some((out, ()))
    }
}

/// All the glyph pictures on one canvas, as tight as the ink, with a margin of two.
fn tight(ink: Vec<Ink>, per_width: f32) -> Option<Cover> {
    if ink.is_empty() {
        return None;
    }
    let x0 = ink.iter().map(|i| i.x).min()? - 2;
    let y0 = ink.iter().map(|i| i.y).min()? - 2;
    let x1 = ink.iter().map(|i| i.x + i.w as i32).max()? + 2;
    let y1 = ink.iter().map(|i| i.y + i.h as i32).max()? + 2;
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut data = vec![0u8; w * h];
    for i in &ink {
        for row in 0..i.h {
            let at = (i.y - y0) as usize + row;
            for col in 0..i.w {
                let to = &mut data[at * w + (i.x - x0) as usize + col];
                *to = (*to).max(i.data[row * i.w + col]);
            }
        }
    }
    Some(Cover { w, h, data, per_width, rtl: false })
}
