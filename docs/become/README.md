# Become: the light can change shape (#1985)

`yantrik-river` can draw the day's grains of light in other shapes than the river, and move them from one shape to another.
What a trip is made of, and who says it, is part 2 (below): part 1 is only the light.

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

## Part 2: the trip is the person's own

Typed, not spoken. No mind, no model, no network, no socket. What is not found is said, never filled in.

- **`crates/yantrik-trip`** (pure: records in, a trip out, no clock, no disk): `find(said, records, now)`. From what was typed ("the
  Bangalore trip", "trip to New Delhi", "our Goa holiday") it takes the name as written; from the calendar events that name it (in
  title or location) the span (an event of several days is the span, else first to last with no more than 3 days between them;
  from now on, else the nearest past one within 60 days); the places in order (an event's location down to its town, or a whole-day
  event whose title is the place; the name itself for days nothing better is known for; at most 7, Home at both ends only with
  travel on the first and last day); and the things (notes whose title names it or whose text does so twice, files whose name
  does; at most 12; each at the event or date it names, else the place it names, else the first day). A note or a file never makes
  a place or a date. The sentence says only what was counted ("Ten days, three places. No notes or files for Coorg yet."), never
  "booked". No dates: `NoDates`, with the notes and files found. A town that is also a word (Nice, Reading, Bath) is found only
  as a whole word with a capital, in a location or in a title about travel.
- **The pipe** (`yantrik-resident-wire`, `docs` in `trip.rs` and `host.rs`): app to shell `{"v":1,"say":"look","text":"..."}` (at
  most 200 characters, at most one a second); shell to app `looking` at once, then `trip` (places with name, days and dates in
  words; things with name, kind, moment; an opaque `open` number for each; the sentence) or `nothing` (a line, and the notes and
  files found, to open). Numbers and short words: no path, no text of a note. The app writes `trip <number> <number>` back, and the
  shell opens only what it handed out: a place opens the Calendar, a note the Notes app (the road a knot from a note uses), a file
  by the person's own default for it. Private mode and the lock give nothing: the guard is asked again right before the line is
  written, under the hold on the host; Private says `private` as the day does, the lock sends one data-free `river` line; both
  forget the numbers.
- **The shell** (`crates/yantrik-ui/src/resident_host.rs`, thin): the calendar from 60 days back to 400 ahead by the reader that is
  there; notes by `yantrik_say::library`; file names (`yantrik_resident_wire::files`) in Documents, Downloads, Desktop and Pictures,
  3 levels deep, no hidden ones, no links followed, at most 5,000, on the thread that answers a look, never the one that draws.
  A source that could not be read, or was cut, is said in the sentence. Nothing of the words, names or paths is logged.
- **In the app**: typing a letter or `/` opens one line at the bottom ("What are you planning?"); while it is open g, t, b, Home and
  the arrows are the line's; Enter looks, Esc closes it. The light lets go at once and goes to the trip when the answer is there,
  never before 1.2 s; nothing found flows home and the line says why, with the notes and files found in the list to open. In the
  trip: the name large, the sentence beside it, names as in part 1b; the list has the places and things in order; Enter (the lantern
  nearest the eye, else the place under it), a click on a lantern, or a row of the list opens it; Esc, Backspace on an empty line or
  Home flows back to today. The corner says what the keys do now, and each thing it says is true. `YANTRIK_RESIDENT_SCENES` and the
  hidden `g`, `t`, `b` are gone.

`cargo run --release -p yantrik-river --example become -- out/ 1280 800 20000 --records trip.json [--say "the Bangalore trip"]`
draws the trip `yantrik-trip` finds in a records file (`{"today", "events", "notes", "files"}`, see the example's header), so any trip can
be photographed.

## Cost

`cargo run --release -p yantrik-resident --example measure` prints the share of one core while the light changes shape, while it
travels in the trip, while the land drifts and when it is still. The soft light around the grains is the river's own, made once from
a quarter-size copy; the land adds no pass of its own.
