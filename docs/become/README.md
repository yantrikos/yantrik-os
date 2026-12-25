# Become: the light can change shape (#1985, part 1)

`yantrik-river` can draw the day's grains of light in other shapes than the river, and move them from one shape to another.
Only the machinery is here: what a trip is made of (part 2) and saying it (part 3) are not.

- **Forms** (`crates/yantrik-river/src/form.rs`): `River` (today's picture, to the pixel), `Days` (1 to 14), `Places`, `Things`, and
  `Gathering`, the slow cloud for while something is being looked up. A `Scene` is several forms, each with a share of the grains and
  a place on the picture. A form invents nothing: it draws the numbers it is handed.
- **The change** (`change.rs`): a pure function of (from, to, progress, seed), 1.6 to 2.4 s. The grain count never changes.
  It can be turned back, or given a new goal, at any moment, and then starts from where the grains are. With Reduce motion it is one
  200 ms cross-fade.
- **Looking at it:** `cargo run --release -p yantrik-river --example become -- out/` writes a still every 100 ms of river, gathering,
  a made-up trip (in that file only) and back, and `out/sheet.ppm`: eight of them on one page. `contact-sheet.png` here is that page.
- **In the app** the scenes are off. `YANTRIK_RESIDENT_SCENES=1` turns on three keys, for tests only: `g` gathers, `d` shows today as
  one day, `b` flows back. No new words, no new data, no new permission.
- **Cost:** `cargo run --release -p yantrik-resident --example measure` prints the share of one core while the light changes shape.
