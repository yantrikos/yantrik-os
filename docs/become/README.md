# Become: the light can change shape (#1985)

`yantrik-river` can draw the day's grains of light in other shapes than the river, and move them from one shape to another.
What a trip is made of, and who says it, is part 2 and 3: here is only the light.

## Part 1: the machinery

- **Forms** (`crates/yantrik-river/src/form.rs`): `River` (today's picture, to the pixel), `Gathering` (the slow cloud for while
  something is being looked up) and `Trip`. A `Scene` is one or more forms, each with a share of the grains and a place on the
  picture. A form invents nothing: it draws the numbers it is handed.
- **The change** (`change.rs`): a pure function of (from, to, progress, seed), 1.6 to 2.4 s. The grain count never changes.
  It can be turned back, or given a new goal, at any moment, and then starts from where the grains are. With Reduce motion it is one
  200 ms cross-fade.

## Part 1b: what it becomes is a place

`Trip` (`crates/yantrik-river/src/trip.rs`) replaces the three small diagrams (days, places, things) with one picture: a night flight
over one land. `night_repo.py` is the sketch it is meant to be, and its numbers are the design (`against-the-sketch.png` puts the
two side by side).

- **Input:** `Trip::new(days, things)`: for each place, in order, how many days it has (1 to 7 places, 1 to 14 days), and for each
  note or file its moment on the way, 0 to 1, and whether it is a note. Nothing else: no place, day or word is made up.
- **The places** stand on a layout of their own (not a map): near on the left at the start, winding away, the return far off; a city
  is never so large that it is on another, and the names have room (a test for each of 1 to 7 places).
- **A city** is bent streets, blocks, a few long bent roads, a bright middle; larger and warmer with more days.
- **The river** of the days runs from one city to the next, wider where the days are fuller, and flows slowly the way the trip goes.
- **Lanterns**: gold for notes, pale for files and bookings, each on a thin thread of light over the day it belongs to; they breathe.
- **The flight in:** from the gathering the grains rise and fall into the land from the near end to the far end, 2.4 s. The camera
  drifts a little and goes along with the eye; it never spins.
- **Travelling:** the same keys and wheel go along the way; the city under the eye is brighter and its lanterns come nearer. Home
  is the first day, `b` goes back to today. The sky is the land's own night with a horizon, and there is no water under it.
- **Names** (`apps/resident/src/labels.rs`, `trip_labels`) come through the same rules as the knots' names: at the cities and
  lanterns, only when the light has settled, never one over another, the city under the eye first.

## Looking at it

`cargo run --release -p yantrik-river --example become -- out/` writes a still every 100 ms of the river, the gathering, the
sketch's made-up trip (in that file only) and the way back, and `out/sheet.ppm`: eight of them on one page. `contact-sheet.png`
here is that page (converted from the `.ppm`). The stills have no names: the app puts those on.

## In the app

The scenes are off. `YANTRIK_RESIDENT_SCENES=1` turns on three keys, for tests only: `g` gathers, `t` flies to the trip the model
was handed with `set_trip` (nothing hands it one yet, so nothing happens), `b` flows back to today. No new words, no new data, no
new permission, no socket and no file read.

## Cost

`cargo run --release -p yantrik-resident --example measure` prints the share of one core while the light changes shape, while it
travels in the trip, while the land drifts and when it is still. The soft light around the grains is the river's own, made once from
a quarter-size copy; the land adds no pass of its own.
