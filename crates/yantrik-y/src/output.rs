//! Which output a point is on, and how large it is in logical pixels (what layer-surface margins
//! are in): from xdg-output when the compositor gives it, else from the current mode and scale.

use super::*;

/// An output, where it is in the layout, and how large.
pub(crate) type OutputAt = (wl_output::WlOutput, (i32, i32), (u32, u32));

/// The logical size of an output: xdg-output's, else the current mode divided by the scale.
/// `None` when the compositor has told nothing usable.
pub(crate) fn logical_size(
    logical: Option<(i32, i32)>,
    mode: Option<(i32, i32)>,
    scale: i32,
) -> Option<(u32, u32)> {
    let positive = |(w, h): (i32, i32)| (w > 0 && h > 0).then_some((w as u32, h as u32));
    logical.and_then(positive).or_else(|| {
        let s = scale.max(1);
        mode.and_then(|(w, h)| positive((w / s, h / s)))
    })
}

impl App {
    /// The output the point is on, else the first there is, with its size. A size the compositor
    /// has not given is `None` (never a guess), and the caller falls back on the window's extent.
    pub(crate) fn output_at(&self, x: i32, y: i32) -> Option<(OutputAt, bool)> {
        let mut first = None;
        for o in self.outputs.outputs() {
            let Some(info) = self.outputs.info(&o) else {
                continue;
            };
            let pos = info.logical_position.unwrap_or((0, 0));
            let mode = info.modes.iter().find(|m| m.current).map(|m| m.dimensions);
            let known = logical_size(info.logical_size, mode, info.scale_factor);
            let size = known.unwrap_or((0, 0));
            if known.is_some()
                && x >= pos.0
                && y >= pos.1
                && x < pos.0 + size.0 as i32
                && y < pos.1 + size.1 as i32
            {
                return Some(((o, pos, size), true));
            }
            first.get_or_insert(((o, pos, size), known.is_some()));
        }
        first
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_logical_size_is_xdg_outputs_else_the_mode_over_the_scale() {
        assert_eq!(logical_size(Some((1280, 720)), None, 1), Some((1280, 720)));
        assert_eq!(logical_size(None, Some((2560, 1440)), 2), Some((1280, 720)));
        assert_eq!(
            logical_size(Some((0, 0)), Some((1280, 800)), 1),
            Some((1280, 800))
        );
        assert_eq!(logical_size(None, None, 1), None);
        assert_eq!(logical_size(None, Some((-1, -1)), 1), None);
    }
}
