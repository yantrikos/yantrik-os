//! The stack's model: where each window sits, how long ago it was used, and what the caption
//! says. No Wayland and no Slint in here, so every rule is a test.
//!
//! labwc owns the order and the selection (the switcher session, `zlabwc_window_switcher_
//! renderer_v1`); this only draws what it is told. A card's depth is how far it is behind the
//! selected window in labwc's own order, so Tab, which moves labwc's selection, moves the stack.

/// One window of a session, as labwc sent it. `app_id` and `title` come from the window's own
/// client: untrusted text, cleaned by [`clean`] before anything draws it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub id: u32,
    pub app_id: String,
    pub title: String,
    pub workspace: String,
    pub current_workspace: bool,
    pub minimized: bool,
    pub focused_at_start: bool,
    /// Milliseconds since the window last had focus; 0 when labwc never saw it focused.
    pub idle_ms: u32,
}

/// How many cards are drawn: the selected one and four behind it. The rest are counted.
pub const VISIBLE: usize = 5;

/// The slot a card sits in, in the 1280×800 frame the design was drawn in; the caller scales
/// it to the output. A card is its window's picture, fitted into the slot (`fit`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub depth: usize,
}

/// The slot at depth `d` (GPT-6 Astra's art direction, 20 Oct 2026): each step back is a tenth
/// smaller and moves up and right by less than the last (144, 128, 112, 96 across; 64, 56, 48,
/// 40 up), so every card behind the front one shows a band of its top and a strip of its right
/// side, its own window content rather than a stack of title bars. The whole stack sits 16 px
/// higher than it did, to leave the caption and the time rail room under it (First light, #1719):
///
/// | depth | x   | y   | w   | h   |
/// |-------|-----|-----|-----|-----|
/// | 0     | 80  | 224 | 640 | 400 |
/// | 1     | 224 | 160 | 576 | 360 |
/// | 2     | 352 | 104 | 512 | 320 |
/// | 3     | 464 | 56  | 448 | 280 |
/// | 4     | 560 | 16  | 384 | 240 |
///
/// `d` may be fractional (mid-glide), past the last drawn depth (fading out at the back) or
/// below 0: the card that was in front, leaving past the viewer, grows a tenth by -1 and drifts
/// a little left and up, which reads as coming toward you without any perspective.
pub fn place_at(d: f32) -> Place {
    let (x, y) = if d < 0.0 {
        (80.0 + 40.0 * d, 224.0 + 14.0 * d)
    } else {
        (80.0 + 144.0 * d - 8.0 * d * (d - 1.0), 224.0 - 64.0 * d + 4.0 * d * (d - 1.0))
    };
    let k = (1.0 - 0.1 * d).max(0.3);
    Place { x, y, w: 640.0 * k, h: 400.0 * k, depth: d.max(0.0).round() as usize }
}

/// A picture of aspect `aspect` (width / height) in the slot (x, y, w, h): as large as fits, its
/// window's own shape, with no frame round it. The front card sits in the slot's bottom-left
/// corner, so its left edge and the caption under it line up whatever the window's shape; a card
/// behind sits top-right, keeping the diagonal's outer edge. Mid-glide it slides between the two.
pub fn fit(slot: (f32, f32, f32, f32), aspect: f32, d: f32) -> (f32, f32, f32, f32) {
    let (x, y, sw, sh) = slot;
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect } else { 1.6 };
    let w = sw.min(sh * aspect);
    let h = w / aspect;
    let back = d.clamp(0.0, 1.0);
    (x + (sw - w) * back, y + (sh - h) * (1.0 - back), w, h)
}

/// How much of the ground's navy is laid over a card at depth `d`: 0 in front, then 8, 15, 22
/// and 28%. The stack stays solid; deeper is darker, never see-through (a translucent window
/// looks spectral, not far away).
pub fn dim(d: f32) -> f32 {
    let table = [0.0, 0.08, 0.15, 0.22, 0.28];
    let d = d.clamp(0.0, 4.0);
    let i = (d.floor() as usize).min(3);
    table[i] + (table[i + 1] - table[i]) * (d - i as f32)
}

/// A card's opacity: 1 in the stack. The card leaving past the front stays whole for its first
/// stretch (to -0.3) and is gone by -0.9; one leaving past the last drawn depth fades from 4 to 5.
pub fn fade(d: f32) -> f32 {
    if d < 0.0 {
        ((d + 0.9) / 0.6).clamp(0.0, 1.0)
    } else if d > 4.0 {
        (1.0 - (d - 4.0)).clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// How much a card shows as the selected one, 0..=1: its edge turns from the stack's grey to
/// the accent over the last third of its way to the front, and stays so as it leaves.
pub fn chosen(d: f32) -> f32 {
    if d < 0.0 {
        1.0
    } else {
        (1.0 - d * 3.0).clamp(0.0, 1.0)
    }
}

/// The parts of a card (x, y, w, h) that the opaque card in front of it, `cover`, leaves showing,
/// in the card's own coordinates: at most four rectangles round the covered part, or the whole
/// card when nothing covers it. Only these are drawn. On this software renderer the pictures and
/// the depth veil hidden under the front card were half of every full frame (520, 20 Oct: 19-21
/// ms a frame with them, 10-11 without). The cover is taken `inset` smaller each side, so the
/// pieces run on under its rounded corners rather than stopping at its square edge.
pub fn uncovered(card: (f32, f32, f32, f32), cover: Option<(f32, f32, f32, f32)>, inset: f32) -> Vec<(f32, f32, f32, f32)> {
    let (cx, cy, cw, ch) = card;
    let whole = vec![(0.0, 0.0, cw, ch)];
    let Some((nx, ny, nw, nh)) = cover else { return whole };
    let (l, t) = ((nx + inset).max(cx), (ny + inset).max(cy));
    let (r, b) = ((nx + nw - inset).min(cx + cw), (ny + nh - inset).min(cy + ch));
    if r <= l || b <= t {
        return whole;
    }
    // Card-local, and whole pixels outward into the covered part, so no seam opens between pieces.
    let (l, t, r, b) = ((l - cx).ceil(), (t - cy).ceil(), (r - cx).floor(), (b - cy).floor());
    let mut out = Vec::new();
    let mut piece = |x: f32, y: f32, w: f32, h: f32| {
        if w > 0.0 && h > 0.0 {
            out.push((x, y, w, h));
        }
    };
    piece(0.0, 0.0, cw, t);
    piece(0.0, b, cw, ch - b);
    piece(0.0, t, l, b - t);
    piece(r, t, cw - r, b - t);
    out
}

/// The rail's strip in the design frame: its top and height. It holds the curve, its shoulders
/// and the ticks; the labels and dots are drawn over it.
pub const STRIP: (f32, f32) = (700.0, 60.0);

/// The stock look's rail: the line #749ec4 and its ticks #a8d7ff.
pub const RAIL_INK: [[f32; 3]; 2] = [[0.455, 0.620, 0.769], [0.659, 0.843, 1.0]];

/// The rail's curve, shoulders and ticks as one transparent premultiplied RGBA strip, `w` x `h`
/// pixels for an output `sx`, `sy` times the design frame, drawn once and blitted (DESIGN.md: "bake
/// ticks and shoulders into a transparent strip"). The line is 1.3 design px, with a faint shoulder
/// of 5 px and a fainter one of 15 below it; quarter-hour ticks are 4 px and hour ticks 9.
pub fn bake_rail(w: u32, h: u32, sx: f32, sy: f32, [line, tick]: [[f32; 3]; 2]) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    let top = STRIP.0 * sy;
    // Source-over of a colour at `a` (0..1) onto a premultiplied pixel.
    let mut put = |x: i32, y: i32, c: [f32; 3], a: f32| {
        if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 || a <= 0.0 {
            return;
        }
        let i = ((y as u32 * w + x as u32) * 4) as usize;
        let k = 1.0 - a.min(1.0);
        for j in 0..3 {
            px[i + j] = (px[i + j] as f32 * k + c[j] * a * 255.0).round().min(255.0) as u8;
        }
        px[i + 3] = (px[i + 3] as f32 * k + a * 255.0).round().min(255.0) as u8;
    };
    let (x0, x1) = (RAIL_X.0 * sx, RAIL_X.1 * sx);
    for xi in (x0.floor() as i32)..=(x1.ceil() as i32) {
        let y = rail_y((xi as f32 + 0.5) / sx) * sy - top;
        let thick = 1.3 * sy;
        // Shoulders under the line, then the line, by how much of each pixel they cover.
        for yi in ((y - 15.0 * sy).floor() as i32)..=((y + thick).ceil() as i32) {
            let (a, b) = (yi as f32, yi as f32 + 1.0);
            let cover = |lo: f32, hi: f32| (b.min(hi) - a.max(lo)).max(0.0);
            put(xi, yi, line, 0.05 * cover(y + thick, y + 15.0 * sy));
            put(xi, yi, line, 0.09 * cover(y + thick, y + 5.0 * sy));
            put(xi, yi, line, cover(y, y + thick));
        }
    }
    for (x, hour, _) in rail_marks() {
        let xi = (x * sx).round() as i32;
        let y = rail_y(x) * sy - top + 1.3 * sy;
        let len = (if hour { 9.0 } else { 4.0 } * sy).round() as i32;
        for k in 0..len {
            put(xi, (y + 1.0).round() as i32 + k, tick, 0.6);
        }
    }
    px
}

/// A picture scaled to `tw` x `th` by averaging the source pixels each lands on (premultiplied
/// RGBA, `sw` x `sh`): done once per picture and size when the stack is still, so a card behind
/// is then blitted 1:1 and never resampled while it is drawn. None for a size that cannot be had.
pub fn scale_down(src: &[u8], sw: u32, sh: u32, tw: u32, th: u32) -> Option<Vec<u8>> {
    if sw == 0 || sh == 0 || tw == 0 || th == 0 || tw > sw || th > sh || src.len() != (sw as usize) * (sh as usize) * 4 {
        return None;
    }
    let mut out = vec![0u8; (tw * th * 4) as usize];
    for ty in 0..th {
        let (y0, y1) = ((ty * sh / th) as usize, (((ty + 1) * sh).div_ceil(th)).min(sh) as usize);
        for tx in 0..tw {
            let (x0, x1) = ((tx * sw / tw) as usize, (((tx + 1) * sw).div_ceil(tw)).min(sw) as usize);
            let mut sum = [0u32; 4];
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = (y * sw as usize + x) * 4;
                    for (c, v) in sum.iter_mut().enumerate() {
                        *v += src[i + c] as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)).max(1) as u32;
            let o = ((ty * tw + tx) * 4) as usize;
            for c in 0..4 {
                out[o + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    Some(out)
}

/// A value easing to a new one over `dur` seconds (cubic ease-out), retargeted from wherever it
/// is: the time line's selected marker, which glides between windows' times and never jumps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tween {
    from: f32,
    to: f32,
    t: f32,
    dur: f32,
}

impl Tween {
    pub fn at(v: f32, dur: f32) -> Tween {
        Tween { from: v, to: v, t: dur, dur }
    }

    pub fn value(&self) -> f32 {
        let u = (self.t / self.dur).clamp(0.0, 1.0);
        let e = 1.0 - (1.0 - u).powi(3);
        self.from + (self.to - self.from) * e
    }

    pub fn retarget(&mut self, to: f32) {
        if to != self.to {
            self.from = self.value();
            self.to = to;
            self.t = 0.0;
        }
    }

    pub fn step(&mut self, dt: f32) {
        self.t = (self.t + dt).min(self.dur);
    }

    pub fn done(&self) -> bool {
        self.t >= self.dur
    }
}

/// How far a card may trail its place, in depths.
pub const LAG_MOST: f32 = 1.0;

/// A card in motion: a critically damped spring from where it is drawn (`pos`) to where it
/// belongs (`target`), both depths in the stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spring {
    pub pos: f32,
    pub vel: f32,
    pub target: f32,
    /// 0..=1: how far a card that re-entered at the back has faded in.
    pub appear: f32,
    /// Leaving past the front; when it is out of sight it re-enters at the back, at `back_to`.
    pub leaving: Option<f32>,
}

impl Spring {
    pub fn at(d: f32) -> Spring {
        Spring { pos: d, vel: 0.0, target: d, appear: 1.0, leaving: None }
    }

    /// A new place. A card sent from the front to the back of an `n`-window list goes forward
    /// out of sight first (toward -1) rather than back through the whole stack; one brought from
    /// the back to the front starts just in front (-1) and comes in.
    pub fn retarget(&mut self, target: f32, n: usize) {
        let half = n as f32 / 2.0;
        if target - self.pos > half {
            // Aimed past -1, so it is out of sight (-0.95) in about half the time a spring would
            // take to creep up to -1 itself.
            self.target = (self.pos.floor() - 1.6).min(-1.6);
            self.leaving = Some(target);
        } else if self.pos - target > half {
            self.pos -= n as f32;
            self.target = target;
            self.leaving = None;
        } else {
            self.target = target;
            self.leaving = None;
        }
    }

    /// A new place reached directly, never round the end of the list (a jump).
    pub fn glide_to(&mut self, target: f32) {
        self.target = target;
        self.leaving = None;
    }

    /// Advance by `dt` seconds (semi-implicit Euler in small steps, which is stable for this
    /// stiffness at any frame rate).
    pub fn step(&mut self, dt: f32, stiffness: f32, appear: f32, n: usize) {
        let mut left = dt;
        while left > 0.0 {
            let h = left.min(0.004);
            let a = -2.0 * stiffness * self.vel - stiffness * stiffness * (self.pos - self.target);
            self.vel += a * h;
            self.pos += self.vel * h;
            left -= h;
        }
        // Never more than LAG_MOST behind its place: a held Tab moves places faster than a soft
        // spring follows, and the card in front must stay the one Alt's release would choose.
        if self.leaving.is_none() && (self.pos - self.target).abs() > LAG_MOST {
            self.pos = self.target + LAG_MOST * (self.pos - self.target).signum();
        }
        if self.appear < 1.0 {
            self.appear = (self.appear + dt / appear).min(1.0);
        }
        if let Some(back) = self.leaving {
            if self.pos <= -0.95 {
                // Out of sight in front: in again at the back, fading in, from just behind its place.
                self.pos = back + 0.6;
                self.vel = 0.0;
                self.target = back;
                self.appear = 0.0;
                self.leaving = None;
            }
        }
        let _ = n;
    }

    /// Close enough to stop: within about a pixel of its place (a depth is ~100 px) and all
    /// but still. The spring's tail would take another 0.3 s for that last pixel.
    pub fn settled(&self) -> bool {
        self.leaving.is_none() && (self.pos - self.target).abs() < 0.01 && self.vel.abs() < 0.1 && self.appear >= 1.0
    }

    /// Moving fast enough that frames may be drawn at reduced size without it showing: still
    /// far from its place, quick, or leaving past the front.
    pub fn fast(&self) -> bool {
        self.leaving.is_some() || self.vel.abs() > 2.0 || (self.pos - self.target).abs() > 0.25
    }

    pub fn snap(&mut self) {
        self.pos = self.target;
        self.vel = 0.0;
        self.appear = 1.0;
    }
}

/// How far `index` is behind `selected` in an `n`-window list.
pub fn depth(index: usize, selected: usize, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    (index + n - selected % n) % n
}

/// Unicode's format characters (general category Cf): bidi overrides and isolates, zero-width
/// spaces and joiners, the soft hyphen, word joiners, the BOM, interlinear annotation marks and
/// tag characters. None draws anything a person can see, and each can make one title look like
/// another or turn text around, so a title loses them all.
pub fn is_format(c: char) -> bool {
    matches!(c,
        '\u{00ad}' | '\u{0600}'..='\u{0605}' | '\u{061c}' | '\u{06dd}' | '\u{070f}' | '\u{0890}'..='\u{0891}'
        | '\u{08e2}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{110bd}' | '\u{110cd}'
        | '\u{13430}'..='\u{1343f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}' | '\u{e0001}'
        | '\u{e0020}'..='\u{e007f}')
}

/// A title or app id fit to draw: control and format characters (bidi, zero-width) dropped,
/// whitespace runs made one space, and at most `max` characters, ending in "…" when cut.
pub fn clean(s: &str, max: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in s.chars() {
        if c.is_control() || is_format(c) {
            if c.is_whitespace() || c == '\n' || c == '\t' {
                space = !out.is_empty();
            }
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if out.chars().count() > max {
        let cut: String = out.chars().take(max.saturating_sub(1)).collect();
        return format!("{}…", cut.trim_end());
    }
    out
}

/// What the window is called on its card: its title, or its app id when it has none.
pub fn name(w: &Window) -> String {
    let title = clean(&w.title, 120);
    if title.is_empty() {
        let app = clean(&w.app_id, 60);
        if app.is_empty() {
            "Untitled window".into()
        } else {
            app
        }
    } else {
        title
    }
}

/// One of our apps, from its window's title: exactly its name ("Notes"), or its name with what it
/// has open ("Notes: Handover", "plan.md - Editor"). A window of ours that declares no app_id
/// (an older app build) has only its title; the shell's own window list matches exactly (it must not
/// count a note as a second Notes), but for an icon the app is what matters.
pub fn our_app(title: &str) -> Option<&'static str> {
    yantrik_ui_kit::app_names::app_id_for_title(title).or_else(|| {
        yantrik_ui_kit::app_names::APP_NAMES
            .iter()
            .find(|(_, name)| {
                title.starts_with(&format!("{name}: "))
                    || title.starts_with(&format!("{name} - "))
                    || title.ends_with(&format!(" - {name}"))
                    || title.ends_with(&format!(" \u{2014} {name}"))
            })
            .map(|(id, _)| *id)
    })
}

/// The id a window's icon is drawn from (AppTile): the shell's icon id for its app id, or for
/// one of ours, which sends none, the app its title names. The Browser this OS ships is Chromium,
/// so its window is drawn with the Browser's icon. Anything else gets its title behind a `~`, which
/// no icon id has, so AppTile draws its initial on the neutral plate: a window titled `files` does
/// not get to wear the Files icon (security review of #876, finding 2).
pub fn icon_id(w: &Window) -> String {
    let declared = clean(&w.app_id, 60).to_lowercase();
    if declared.is_empty() {
        let title = clean(&w.title, 120);
        return our_app(&title).map(str::to_string).unwrap_or_else(|| format!("~{title}"));
    }
    match declared.as_str() {
        "chromium" | "chromium-browser" => "browser".into(),
        _ => yantrik_ui_kit::app_names::icon_id_for(&declared),
    }
}

/// Minutes in a day.
pub const DAY: f32 = 1440.0;

/// Where a window was last active, against the local day the session sample (`now`) is in. There
/// is no wall clock in the protocol, only how long ago (`idle_ms`), so the time of day is the
/// sample's local minute less that.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LastActive {
    /// labwc never saw the window focused (`idle_ms` 0): no time, so no point on the rail.
    Unknown,
    /// Today, at this minute of the day (0..1440, fractional).
    Today(f32),
    /// Before today's midnight, at this minute of the day before it; not more than a day back.
    Yesterday(f32),
    /// More than a day before today's midnight.
    Older,
}

/// When a window last had focus, from how long ago and the session sample's local minute of the
/// day (0..1440).
pub fn last_active(idle_ms: u32, now: f32) -> LastActive {
    if idle_ms == 0 {
        return LastActive::Unknown;
    }
    let now = now.clamp(0.0, DAY);
    let back = idle_ms as f32 / 60_000.0;
    if back <= now {
        return LastActive::Today(now - back);
    }
    let before_midnight = back - now;
    if before_midnight <= DAY {
        LastActive::Yesterday(DAY - before_midnight)
    } else {
        LastActive::Older
    }
}

/// The rail's left and right ends in the 1280x800 design frame; the local day runs across it
/// (the desk's day arc, DESIGN.md: x = 60 + 1160 * minute / 1440).
pub const RAIL_X: (f32, f32) = (60.0, 1220.0);
/// The rail's top at its middle (noon) and how far its ends sit below that: the desk's arc, but
/// shallower (the desk's falls 0.0002 * 580^2 = 67 px over the same run), so it fits a strip
/// under the caption.
pub const RAIL_APEX: f32 = 716.0;
pub const RAIL_DROP: f32 = 26.0;

/// The x of a minute of the day on the rail (design pixels), clamped to the day.
pub fn rail_x(minute: f32) -> f32 {
    RAIL_X.0 + (RAIL_X.1 - RAIL_X.0) * minute.clamp(0.0, DAY) / DAY
}

/// The y of the rail's curve at design x.
pub fn rail_y(x: f32) -> f32 {
    let u = (x - 640.0) / ((RAIL_X.1 - RAIL_X.0) / 2.0);
    RAIL_APEX + RAIL_DROP * u * u
}

/// Where a window's dot goes on the rail: its time today; a window from before today at the day's
/// true boundary (midnight, the rail's left end); none for an unknown time.
pub fn rail_point(l: LastActive) -> Option<f32> {
    match l {
        LastActive::Unknown => None,
        LastActive::Today(m) => Some(rail_x(m)),
        LastActive::Yesterday(_) | LastActive::Older => Some(rail_x(0.0)),
    }
}

/// "08:42" for a minute of the day.
pub fn clock(minute: f32) -> String {
    let m = (minute.clamp(0.0, DAY - 1.0)).floor() as u32;
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// The word or time over the rail's marker: a clock time only for today; a window from before
/// today says "yesterday" or "earlier", never a time placed at midnight.
pub fn marker_label(l: LastActive) -> String {
    match l {
        LastActive::Today(m) => clock(m),
        LastActive::Yesterday(_) => "yesterday".into(),
        LastActive::Older => "earlier".into(),
        LastActive::Unknown => String::new(),
    }
}

/// The caption's "Last active at 08:42", said plainly for the other cases too.
pub fn last_active_text(l: LastActive) -> String {
    match l {
        LastActive::Unknown => "Last active time unknown".into(),
        LastActive::Today(m) => format!("Last active at {}", clock(m)),
        LastActive::Yesterday(m) => format!("Last active yesterday at {}", clock(m)),
        LastActive::Older => "Last active before yesterday".into(),
    }
}

/// The rail's marks: every quarter hour (96 and the day's end), longer on the hour, labelled
/// every third hour. (design x, on the hour, label)
pub fn rail_marks() -> Vec<(f32, bool, Option<String>)> {
    (0..=96u32)
        .map(|i| {
            let minute = i as f32 * 15.0;
            let label = (i % 12 == 0).then(|| if i == 96 { "24:00".to_string() } else { clock(minute) });
            (rail_x(minute), i % 4 == 0, label)
        })
        .collect()
}

/// The window type-to-jump goes to: the first, from the selected one onwards in labwc's order,
/// whose name or app id has a word starting with `typed` (case ignored). None when nothing
/// matches or nothing was typed.
pub fn jump(windows: &[Window], selected: usize, typed: &str) -> Option<usize> {
    let typed = typed.trim().to_lowercase();
    if typed.is_empty() || windows.is_empty() {
        return None;
    }
    let n = windows.len();
    (0..n).map(|i| (selected + i) % n).find(|&i| {
        let w = &windows[i];
        let hay = format!("{} {}", name(w), clean(&w.app_id, 60)).to_lowercase();
        hay.split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(&typed)) || hay.starts_with(&typed)
    })
}

/// Where a window is: its app when the title does not say it, its desktop, and "minimized".
pub fn place(w: &Window) -> Vec<String> {
    let mut parts = Vec::new();
    // The app, when the title does not already say it: "Notes · this desktop" for a note.
    // One of ours is said by its name, never by the id it declares: its windows declare their
    // program now (`yantrik-calendar`, #877), and that id under the name read "yantrik-calendar ·
    // this desktop" for a window already called Calendar (VM 542, 12 Nov 2026). Anyone else's
    // app is said by the id it gave, as before.
    let named = |id: &str| yantrik_ui_kit::app_names::APP_NAMES.iter().find(|(a, _)| *a == id).map(|(_, n)| n.to_string());
    let declared = clean(&w.app_id, 40);
    let app = if declared.is_empty() {
        our_app(&clean(&w.title, 120)).and_then(named).unwrap_or_default()
    } else if declared.starts_with("yantrik-") {
        named(&yantrik_ui_kit::app_names::icon_id_for(&declared.to_lowercase())).unwrap_or(declared)
    } else {
        declared
    };
    if !app.is_empty() && !name(w).to_lowercase().contains(&app.to_lowercase()) {
        parts.push(app);
    }
    let ws = clean(&w.workspace, 40);
    parts.push(if w.current_workspace { "this desktop".to_string() } else if ws.is_empty() { "another desktop".into() } else { ws });
    if w.minimized {
        parts.push("minimized".into());
    }
    parts
}

/// The caption on the stack: "Last active at 14:26 · this desktop", `now` being the session
/// sample's minute of the local day.
pub fn caption_line(w: &Window, now: f32) -> String {
    let mut parts = vec![last_active_text(last_active(w.idle_ms, now))];
    parts.extend(place(w));
    parts.join(" · ")
}

/// The primary button: "Open Notes". The app's name for one of ours, else the id it declared
/// (cleaned, short), else "window". Never the title: a title is anyone's to write.
pub fn open_label(w: &Window) -> String {
    let icon = icon_id(w);
    let app = yantrik_ui_kit::app_names::APP_NAMES
        .iter()
        .find(|(id, _)| *id == icon)
        .map(|(_, n)| n.to_string())
        .unwrap_or_else(|| clean(&w.app_id, 24));
    if app.is_empty() {
        "Open window".into()
    } else {
        format!("Open {app}")
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn marker_label_never_puts_an_old_window_at_midnight() {
        use super::*;
        assert_eq!(marker_label(LastActive::Today(870.0)), "14:30");
        assert_eq!(marker_label(LastActive::Yesterday(1.0)), "yesterday");
        assert_eq!(marker_label(LastActive::Older), "earlier");
        assert_eq!(marker_label(LastActive::Unknown), "");
    }

    use super::*;

    fn win(id: u32, title: &str, idle_ms: u32) -> Window {
        Window {
            id,
            app_id: String::new(),
            title: title.into(),
            workspace: "Workspace 1".into(),
            current_workspace: true,
            minimized: false,
            focused_at_start: false,
            idle_ms,
        }
    }

    #[test]
    fn the_selected_card_is_in_front_and_the_rest_step_back_in_labwcs_order() {
        assert_eq!(depth(2, 2, 5), 0);
        assert_eq!(depth(3, 2, 5), 1);
        assert_eq!(depth(1, 2, 5), 4, "the one before the selection is the deepest");
        let (front, back) = (place_at(0.0), place_at(4.0));
        assert!(back.w < front.w && back.x > front.x && back.y < front.y);
        assert_eq!((front.x, front.y, front.w, front.h), (80.0, 224.0, 640.0, 400.0));
    }

    #[test]
    fn a_title_cannot_draw_controls_or_turn_text_around() {
        assert_eq!(clean("Bank\u{202e}moc.live\u{1b}[2J\n  x", 80), "Bankmoc.live[2J x");
        assert_eq!(clean("  spaced \t out  ", 80), "spaced out");
        // Look-alikes: zero-width space, joiner, word joiner, soft hyphen, BOM, a tag character.
        assert_eq!(clean("Pay\u{200b}Pal\u{200d}\u{2060}\u{00ad}\u{feff}\u{e0041}", 80), "PayPal");
        assert_eq!(clean(&"a".repeat(200), 10).chars().count(), 10);
        assert!(clean(&"a".repeat(200), 10).ends_with('…'));
    }

    #[test]
    fn a_window_with_no_title_is_named_by_its_app_or_says_so() {
        let mut w = win(1, "  ", 0);
        assert_eq!(name(&w), "Untitled window");
        w.app_id = "foot".into();
        assert_eq!(name(&w), "foot");
        assert_eq!(icon_id(&w), "foot");
    }

    // 14:30 on the session's clock.
    const NOW: f32 = 14.0 * 60.0 + 30.0;

    #[test]
    fn a_known_time_sits_where_the_day_puts_it() {
        // 4 minutes ago at 14:30 is 14:26, on the rail's day axis: 60 + 1160 * 866 / 1440.
        let l = last_active(4 * 60_000, NOW);
        assert_eq!(l, LastActive::Today(866.0));
        let x = rail_point(l).unwrap();
        assert!((x - (60.0 + 1160.0 * 866.0 / 1440.0)).abs() < 1e-3, "{x}");
        assert_eq!(last_active_text(l), "Last active at 14:26");
        // Noon is the middle of the rail, and its curve's top.
        assert_eq!(rail_x(720.0), 640.0);
        assert_eq!(rail_y(640.0), RAIL_APEX);
        assert!(rail_y(60.0) > rail_y(640.0) && (rail_y(60.0) - rail_y(1220.0)).abs() < 1e-3);
        assert_eq!(rail_y(60.0), RAIL_APEX + RAIL_DROP);
    }

    #[test]
    fn an_unknown_time_gets_no_point() {
        let l = last_active(0, NOW);
        assert_eq!(l, LastActive::Unknown);
        assert_eq!(rail_point(l), None, "not 'now', not midnight: nowhere");
        assert_eq!(last_active_text(l), "Last active time unknown");
    }

    #[test]
    fn a_window_older_than_today_sits_on_the_day_boundary() {
        // 15 h ago at 14:30 is 23:30 yesterday; 3 days ago is just older.
        let y = last_active(15 * 3_600_000, NOW);
        assert_eq!(y, LastActive::Yesterday(23.0 * 60.0 + 30.0));
        assert_eq!(rail_point(y), Some(RAIL_X.0), "midnight's end of the rail");
        assert_eq!(last_active_text(y), "Last active yesterday at 23:30");
        let o = last_active(3 * 24 * 3_600_000, NOW);
        assert_eq!(o, LastActive::Older);
        assert_eq!(rail_point(o), Some(RAIL_X.0));
        // Exactly midnight is still today; a minute before it is not.
        assert_eq!(last_active((NOW as u32) * 60_000, NOW), LastActive::Today(0.0));
        assert!(matches!(last_active((NOW as u32 + 1) * 60_000, NOW), LastActive::Yesterday(_)));
        // The clock itself is a sample: before midnight and after it are both in the day.
        assert_eq!(last_active(60_000, 0.5), LastActive::Yesterday(1439.5));
    }

    #[test]
    fn the_rail_marks_every_quarter_hour_and_labels_every_third_hour() {
        let marks = rail_marks();
        assert_eq!(marks.len(), 97);
        assert_eq!(marks.iter().filter(|m| m.1).count(), 25, "an hour tick each hour, 0 to 24");
        let labels: Vec<_> = marks.iter().filter_map(|m| m.2.clone()).collect();
        assert_eq!(labels, ["00:00", "03:00", "06:00", "09:00", "12:00", "15:00", "18:00", "21:00", "24:00"]);
        assert_eq!((marks[0].0, marks[96].0), RAIL_X);
    }

    #[test]
    fn the_baked_rail_has_a_line_ticks_and_nothing_else() {
        let (w, h) = (1280u32, 60u32);
        let px = bake_rail(w, h, 1.0, 1.0, RAIL_INK);
        let alpha = |x: u32, y: u32| px[((y * w + x) * 4 + 3) as usize];
        let top = STRIP.0;
        // The line at noon, a hair above it empty, outside the rail's ends empty.
        let ly = (rail_y(640.0) - top) as u32;
        assert!(alpha(640, ly) > 200 && alpha(640, ly - 2) == 0);
        assert_eq!(alpha(20, ly), 0);
        // An hour tick under 06:00 is 9 px long, a quarter tick 4.
        let col = |x: u32| (0..h).filter(|&y| alpha(x, y) >= 150).count();
        let hour = rail_x(360.0).round() as u32;
        let quarter = rail_x(375.0).round() as u32;
        assert!(col(hour) >= 9 + 1 && col(hour) > col(quarter) + 3, "{} {}", col(hour), col(quarter));
    }

    #[test]
    fn a_scaled_picture_keeps_its_average_and_refuses_to_grow() {
        let src: Vec<u8> = (0..4 * 4).flat_map(|i| [i as u8 * 10, 0, 0, 255]).collect();
        let out = scale_down(&src, 4, 4, 2, 2).unwrap();
        // The top-left 2x2 of source reds (0, 10, 40, 50) average 25.
        assert_eq!(out[0], 25);
        assert_eq!(out[3], 255);
        assert!(scale_down(&src, 4, 4, 8, 8).is_none());
        assert!(scale_down(&src[..10], 4, 4, 2, 2).is_none());
    }

    /// The stack for a list of `n` windows: one slot per card shown, front first.
    fn stack(n: usize) -> Vec<(Place, f32, f32)> {
        (0..n.min(VISIBLE)).map(|d| (place_at(d as f32), dim(d as f32), fade(d as f32))).collect()
    }

    #[test]
    fn the_depth_layout_holds_for_1_2_4_and_8_windows() {
        for (n, shown) in [(1usize, 1usize), (2, 2), (4, 4), (8, 5)] {
            let s = stack(n);
            assert_eq!(s.len(), shown, "{n} windows");
            // The front card is whole: no veil, in its slot, 100% opaque.
            assert_eq!((s[0].0.x, s[0].0.y, s[0].0.w, s[0].0.h, s[0].1, s[0].2), (80.0, 224.0, 640.0, 400.0, 0.0, 1.0));
            for pair in s.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                assert!(b.0.w < a.0.w && b.0.h < a.0.h, "deeper is smaller ({n})");
                assert!(b.0.y < a.0.y, "deeper is higher ({n})");
                assert!(b.1 > a.1, "deeper is darker ({n})");
            }
            // Solid, never see-through: every shown card is fully opaque and its veil is partial.
            assert!(s.iter().all(|c| c.2 == 1.0 && c.1 < 0.5), "{n} windows");
            // And all of it is on the 1280x800 frame, above the caption (y 636).
            assert!(s.iter().all(|c| c.0.y >= 0.0 && c.0.y + c.0.h <= 636.0 && c.0.x + c.0.w <= 1280.0), "{n} windows");
        }
        // The stack is one parameter: depth 1.5 is between depths 1 and 2 in every quantity.
        let (a, m, b) = (place_at(1.0), place_at(1.5), place_at(2.0));
        assert!(m.w < a.w && m.w > b.w && m.y < a.y && m.y > b.y && dim(1.5) > dim(1.0) && dim(1.5) < dim(2.0));
    }

    #[test]
    fn typing_jumps_to_the_next_window_with_a_word_that_starts_so() {
        let ws = vec![win(1, "Weather", 1), win(2, "Containers", 1), win(3, "plan.md · Tumble", 1)];
        assert_eq!(jump(&ws, 0, "tum"), Some(2));
        assert_eq!(jump(&ws, 0, "CON"), Some(1));
        assert_eq!(jump(&ws, 2, "w"), Some(0), "wraps round from the selection");
        assert_eq!(jump(&ws, 0, "zzz"), None);
        assert_eq!(jump(&ws, 0, ""), None);
    }

    #[test]
    fn the_caption_says_where() {
        let mut w = win(1, "Weather", 4 * 60_000);
        assert_eq!(place(&w).join(" · "), "this desktop");
        w.current_workspace = false;
        w.workspace = "Workspace 2".into();
        w.minimized = true;
        assert_eq!(place(&w).join(" · "), "Workspace 2 · minimized");
    }

    #[test]
    fn a_window_of_ours_is_drawn_with_its_apps_icon() {
        assert_eq!(icon_id(&win(1, "System Monitor", 1)), "sysmonitor");
        assert_eq!(icon_id(&win(2, "Notes: Handover", 1)), "notes");
        assert_eq!(icon_id(&win(3, "plan.md - Editor", 1)), "editor");
        let mut c = win(4, "Yantrik OS - Chromium", 1);
        c.app_id = "chromium".into();
        assert_eq!(icon_id(&c), "browser");
        c.app_id = "yantrik-system-monitor".into();
        assert_eq!(icon_id(&c), "sysmonitor");
        assert_eq!(icon_id(&win(5, "labwc - WL-1", 1)), "~labwc - WL-1", "unknown: its title, for the initial");
        assert_eq!(icon_id(&win(6, "files", 1)), "~files", "a title cannot borrow one of our icons");
        assert_eq!(yantrik_ui_kit::app_tile::initial("~files"), "F", "and its initial is still its own");
    }

    #[test]
    fn the_caption_says_when_by_the_clock_and_the_button_names_the_app() {
        let mut w = win(1, "Handover", 4 * 60_000);
        w.app_id = "yantrik-notes".into();
        assert_eq!(caption_line(&w, NOW), "Last active at 14:26 · Notes · this desktop");
        assert_eq!(open_label(&w), "Open Notes");
        let w = win(2, "Evil\u{202e}Title", 0);
        assert_eq!(caption_line(&w, NOW), "Last active time unknown · this desktop");
        assert_eq!(open_label(&w), "Open window", "a title is never the button's text");
    }

    #[test]
    fn a_note_says_which_app_it_is_in() {
        let w = win(1, "Handover - Editor", 2 * 60_000);
        assert_eq!(place(&w).join(" · "), "this desktop", "the title already says Editor");
        let w = win(1, "Notes", 2 * 60_000);
        assert_eq!(place(&w).join(" · "), "this desktop");
    }

    /// Our windows declare their program now. The caption says the app's name where the title
    /// does not, and never the id.
    #[test]
    fn one_of_ours_is_said_by_its_name_and_never_by_the_id_it_declares() {
        let mut w = win(1, "Calendar", 2 * 60_000);
        w.app_id = "yantrik-calendar".into();
        assert_eq!(place(&w).join(" · "), "this desktop", "the title already says Calendar");
        let mut w = win(2, "Handover", 2 * 60_000);
        w.app_id = "yantrik-notes".into();
        assert_eq!(place(&w).join(" · "), "Notes · this desktop");
        let mut w = win(3, "CPU", 2 * 60_000);
        w.app_id = "yantrik-system-monitor".into();
        assert_eq!(place(&w).join(" · "), "System Monitor · this desktop");
        let mut w = win(4, "report.pdf", 2 * 60_000);
        w.app_id = "evince".into();
        assert_eq!(place(&w).join(" · "), "evince · this desktop", "anyone else's app is said as it said itself");
    }

    #[test]
    fn the_slots_are_the_art_directions() {
        let want = [
            (80.0, 224.0, 640.0, 400.0),
            (224.0, 160.0, 576.0, 360.0),
            (352.0, 104.0, 512.0, 320.0),
            (464.0, 56.0, 448.0, 280.0),
            (560.0, 16.0, 384.0, 240.0),
        ];
        for (d, (x, y, w, h)) in want.into_iter().enumerate() {
            let p = place_at(d as f32);
            assert!((p.x - x).abs() < 1e-3 && (p.y - y).abs() < 1e-3 && (p.w - w).abs() < 1e-3 && (p.h - h).abs() < 1e-3, "depth {d}: {p:?}");
        }
        // Every card behind shows a band above and a strip to the right of the one in front of it.
        for d in 1..VISIBLE {
            let (a, b) = (place_at(d as f32 - 1.0), place_at(d as f32));
            assert!(b.y + 39.0 < a.y && b.x + b.w > a.x + a.w + 31.0, "depth {d} is hidden");
        }
        // Leaving past the front: a tenth bigger by -1, a little left and up.
        let out = place_at(-1.0);
        assert_eq!((out.x, out.y, out.w, out.h), (40.0, 210.0, 704.0, 440.0));
        let mid = place_at(0.5);
        assert!(mid.w < place_at(0.0).w && mid.w > place_at(1.0).w);
    }

    #[test]
    fn a_picture_keeps_its_shape_with_no_frame() {
        let slot = (80.0, 240.0, 640.0, 400.0);
        assert_eq!(fit(slot, 1.6, 0.0), slot, "a 16:10 window fills its slot");
        // A tall window in front: as tall as the slot, on its left edge.
        assert_eq!(fit(slot, 0.8, 0.0), (80.0, 240.0, 320.0, 400.0));
        // A wide one behind: as wide as the slot, at its top.
        assert_eq!(fit(slot, 3.2, 1.0), (80.0, 240.0, 640.0, 200.0));
        let (_, y, _, h) = fit(slot, 3.2, 0.0);
        assert_eq!(y + h, 640.0, "in front it sits on the slot's bottom");
        assert_eq!(fit(slot, f32::NAN, 0.0), slot);
    }

    #[test]
    fn only_what_the_card_in_front_leaves_showing_is_drawn() {
        let card = (224.0, 176.0, 576.0, 360.0);
        let front = (80.0, 240.0, 640.0, 400.0);
        let parts = uncovered(card, Some(front), 12.0);
        // A band along the top, down to 12 px under the front card's edge; a strip down the right.
        assert_eq!(parts, vec![(0.0, 0.0, 576.0, 76.0), (484.0, 76.0, 92.0, 284.0)]);
        let drawn: f32 = parts.iter().map(|p| p.2 * p.3).sum();
        assert!(drawn < 0.35 * card.2 * card.3, "most of it is hidden: {drawn}");
        assert_eq!(uncovered(card, None, 12.0), vec![(0.0, 0.0, 576.0, 360.0)]);
        assert_eq!(uncovered(card, Some((900.0, 0.0, 100.0, 100.0)), 12.0), vec![(0.0, 0.0, 576.0, 360.0)], "not touching");
        // Covered on all sides but a hole: four pieces round it.
        assert_eq!(uncovered((0.0, 0.0, 100.0, 100.0), Some((28.0, 28.0, 44.0, 44.0)), 12.0).len(), 4);
    }

    #[test]
    fn the_marker_glides_and_is_retargeted_from_where_it_is() {
        let mut m = Tween::at(140.0, 0.18);
        assert!(m.done());
        m.retarget(300.0);
        m.step(0.09);
        let half = m.value();
        assert!(half > 220.0 && half < 300.0, "eases out: {half}");
        m.retarget(140.0);
        assert_eq!(m.value(), half, "no jump on a new target");
        m.step(0.2);
        assert!(m.done() && m.value() == 140.0);
    }

    fn run(sp: &mut Spring, seconds: f32) {
        let mut t = 0.0;
        while t < seconds {
            sp.step(0.016, 22.0, 0.16, 4);
            t += 0.016;
        }
    }

    #[test]
    fn a_card_springs_to_its_place_without_overshoot() {
        let mut sp = Spring::at(1.0);
        sp.retarget(0.0, 4);
        let mut lowest = f32::MAX;
        for _ in 0..40 {
            sp.step(0.016, 22.0, 0.16, 4);
            lowest = lowest.min(sp.pos);
        }
        assert!(lowest > -0.01, "overshot to {lowest}");
        assert!((sp.pos - 0.0).abs() < 0.01);
    }

    #[test]
    fn tab_sends_the_front_card_out_forward_and_back_in_at_the_back() {
        // 4 windows, Tab: the front card (0) now belongs at 3. It leaves toward -1 first.
        let mut sp = Spring::at(0.0);
        sp.retarget(3.0, 4);
        assert!(sp.target < 0.0 && sp.leaving == Some(3.0));
        run(&mut sp, 1.0);
        assert!(sp.leaving.is_none() && (sp.pos - 3.0).abs() < 0.01 && sp.appear == 1.0);
    }

    #[test]
    fn a_jump_glides_straight_and_stays_solid() {
        // Typing a name three back in five: that card comes straight forward, through the stack.
        let mut sp = Spring::at(3.0);
        sp.glide_to(0.0);
        let mut t = 0.0;
        while t < 1.0 {
            sp.step(0.016, 15.0, 0.24, 5);
            assert!(sp.pos >= -1e-3 && fade(sp.pos) == 1.0, "went round, or faded: {}", sp.pos);
            t += 0.016;
        }
        assert!(sp.settled());
    }

    #[test]
    fn shift_tab_brings_the_back_card_in_from_the_front() {
        let mut sp = Spring::at(3.0);
        sp.retarget(0.0, 4);
        assert_eq!(sp.pos, -1.0);
        run(&mut sp, 1.0);
        assert!((sp.pos - 0.0).abs() < 0.01);
    }

    #[test]
    fn held_tab_keeps_cards_moving_without_stopping() {
        // A new target every 40 ms (key repeat): the card never stops between them.
        let mut sp = Spring::at(4.0);
        let mut slowest = f32::MAX;
        for k in 1..=4 {
            sp.retarget(4.0 - k as f32, 8);
            for _ in 0..3 {
                sp.step(0.0134, 22.0, 0.16, 8);
                slowest = slowest.min(sp.vel.abs());
            }
        }
        assert!(slowest > 1.0, "the card nearly stopped: {slowest}");
    }

    #[test]
    fn the_stack_is_solid_and_only_the_ends_fade() {
        assert_eq!(fade(0.0), 1.0);
        assert_eq!(fade(3.5), 1.0);
        assert_eq!(fade(-0.2), 1.0, "the leaving card is whole at first");
        assert_eq!(fade(-0.9), 0.0);
        assert_eq!(fade(4.5), 0.5);
        assert_eq!(dim(0.0), 0.0);
        assert!((dim(1.0) - 0.08).abs() < 1e-6 && (dim(4.0) - 0.28).abs() < 1e-6 && (dim(2.5) - 0.185).abs() < 1e-6);
        assert_eq!(dim(-0.5), 0.0);
        assert_eq!((chosen(0.0), chosen(-0.5), chosen(0.5)), (1.0, 1.0, 0.0));
    }

    #[test]
    fn a_held_tab_never_leaves_the_front_card_behind_the_selection() {
        // Soft spring (12), a new place every 40 ms for a second: it trails by at most a depth.
        let mut sp = Spring::at(20.0);
        for k in 1..=25 {
            sp.retarget(20.0 - k as f32, 64);
            for _ in 0..3 {
                sp.step(0.0134, 12.0, 0.24, 64);
                assert!((sp.pos - sp.target).abs() <= LAG_MOST + 1e-4);
            }
        }
    }


    #[test]
    fn a_step_is_sharp_by_a_fifth_of_a_second_and_done_by_half() {
        let mut sp = Spring::at(1.0);
        sp.retarget(0.0, 6);
        let (mut sharp_at, mut done_at, mut t) = (None, None, 0.0f32);
        while t < 1.0 {
            sp.step(0.016, 15.0, 0.24, 6);
            t += 0.016;
            if sharp_at.is_none() && !sp.fast() {
                sharp_at = Some(t);
            }
            if done_at.is_none() && sp.settled() {
                done_at = Some(t);
            }
        }
        let (sharp, done) = (sharp_at.unwrap(), done_at.unwrap());
        assert!(sharp < 0.25, "full size only from {sharp} s");
        assert!(done < 0.5, "settled only at {done} s");
    }
}
