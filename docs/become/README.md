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
  Bangalore trip", "trip to the Maldives", "our Goa holiday") it takes the name as written ("New York City" is looked for as "New
  York"; "bank holiday", "don't trip" and "I am not going on the Bangalore trip" name no trip); from the calendar events that name
  it (in title or location) the span (a whole-day event, or one of 24 hours or more, is the span: a night flight that ends the
  next morning is not; else first to last of single events with no more than 3 days between them; from now on, else the nearest
  past one within 60 days); the places in order; and the things.
  - **A place** is the town of an event's location: split at commas, words with digits and empty parts dropped, then while more
    than one part is left the last is dropped if it is a country, a known state or province (India, US, Canada, Australia, UK,
    Germany; not New York) or two to three capitals, and then such a code at the end of what is left ("Sydney NSW"): "Mysore,
    Karnataka, India" is Mysore. A link is no place, and neither is a location with no comma that has a word of a call or a
    room (Zoom, Meet, Teams, Webex, Phone, Call, Online, Office, Home, Room, TBD). A whole-day title is a place only when
    a note, a file, a location or the trip's own title names it too, or it is a town of `yantrik-towns` ("Coorg" is; "Good
    Friday" and "Rent Due" are not). For days nothing better is known for, the trip's own name stands. At most 7 (Home at both ends only
    with travel on the first and last day).
  - **Counted by name:** Bangalore, Mysore, Coorg, Bangalore is three places, not four (the picture still has four stops).
  - **A thing** is a note whose title names the trip or a place, or whose text does so twice, or a file whose name does. It
    hangs at the picture's own place: the event or date it names, else the place it names, else the place that has the trip's
    name, else the first. Its moment on the way is the picture's (`yantrik_river::moment_at`, from `Trip::along`), never the
    calendar's day count: Home and the first place share a day. At most 12 in all and 4 at one place; the rest are counted and
    said with the place ("and 3 more").
  - **The sentence** says only what was counted: "Ten days, three places. No notes or files for Coorg yet." A place is lacking
    when no note or file found names it, drawn or not; never "booked". No dates: `NoDates`, with the notes and files found. A
    town that is also a word (Nice, Reading, Bath) is found only as a whole word with a capital, in a location or in a title about
    travel. The search is linear: 1,000 events, 400 long notes and 5,000 files take well under 200 ms (its tests measure it).
  - **`crates/yantrik-towns`** is the one list of towns people travel to (data and `is_town`), for whoever needs to know that a
    word is a place. The installer's city list (`installer_cities`, #1989) lives on `feat/1989-city`, not on this branch; it
    can use this crate once both are merged.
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
  3 levels deep, no hidden ones, no links followed (a root that is a link is not entered), at most 5,000 and at most 2 s (said when it
  stopped), on the thread that answers a look, never the one that draws.
  A source that could not be read, or was cut, is said in the sentence. Nothing of the words, names or paths is logged.
- **In the app**: typing a letter or `/` opens one line at the bottom ("What are you planning?"); while it is open g, t, b, Home and
  the arrows are the line's; Enter looks, Esc closes it. The light lets go at once and goes to the trip when the answer is there,
  never before 1.2 s; nothing found flows home and the line says why, with the notes and files found in the list to open. The line is
  the line's from everywhere: with the list focused, letters, the space and Enter belong to it once it is open. In the
  trip: the name large, the sentence beside it, names as in part 1b; the list has the places and things in order; Enter (the lantern
  nearest the eye, else the place under it), a click on a lantern, or a row of the list opens it; Esc, Backspace on an empty line or
  Home flows back to today. The corner says what the keys do now, and each thing it says is true. `YANTRIK_RESIDENT_SCENES` and the
  hidden `g`, `t`, `b` are gone. When the pipe closes on a trip the picture and its words stay as they are (no clock is said).

`cargo run --release -p yantrik-river --example become -- out/ 1280 800 20000 --records trip.json [--say "the Bangalore trip"]`
draws the trip `yantrik-trip` finds in a records file (`{"today", "events", "notes", "files"}`, see the example's header), so any trip can
be photographed; with a records file the sheet has a third row, that trip at rest with the eye at the start, a third of the way,
two thirds, and at the end. `contact-sheet.png` is made with `records.json` here (Home, flights, a Bangalore trip, dinner at
Karavalli, a stay in Whitefield, the Mysore Palace, Coorg; two notes and two files): "Ten days, three places. No notes or files for
Coorg yet.", the tickets over Mysore, three papers at Bangalore standing apart.
Lanterns at one place stand apart along the way and at different heights, each on its own thread, none outside the picture.

## Part 3: say it from anywhere

A trip said anywhere is Resident's, with no mind, no model, no network and no socket.

- **The phrase** (`crates/yantrik-say/src/trip.rs`, rules in its header; `yantrik_trip::phrase_name`): the sentence is **only** a trip
  said, and only in the forms that **name it or ask to see it** (`yantrik-trip/src/phrase.rs`): "the Bangalore trip", "Bangalore trip",
  "my trip to Goa", after "show me", "open", "see", "go to", "take me to", with or without "please" at either end, and the sentence of
  the scene, "I'm planning the Bangalore trip". Whatever asks a question, asks for work ("plan", "find", "book"), or says something
  about the trip is the mind's, whole; a festival ("the Christmas holiday") is not a place. Resident is on and the day may be shown now (`World::resident_on`: switched on, not Private, not locked), and an event of
  the calendar names it (`World::trip_events`, 60 days back to 400 ahead, the same `find` the trip is made with). Every other lane's
  sentence is read first: a trip is only what nothing else claims. Otherwise it is the mind's, as before; no mind, the calm answer.
- **Who may ask is not loosened** (`lane::read_for`): the person's own typed words (the Lens composer) and a sure held-key utterance.
  A mind, a program, a card, the queue, follow mode and a wake word cannot open a trip. The launcher's ask reaches the lane as
  `Tapped` (`turn_source::lane_origin`), so it does not open one either: that is the rule as it was, and it is not changed here.
- **When it did not happen** (`yantrik_resident_wire::went`): "Here is Bangalore." is said only when Resident was told or is being
  started with the pipe. When the program is missing, started without the pipe, or a Resident is open that this shell has no pipe to,
  the words are forgotten and one plain line says what is so, with "Ask the Mind instead". Private mode's end (`live`) is written
  before a `go`, so a trip said within five seconds of it is not lost.
- **A lock or Private mode ends what waits** (`yantrik_resident_wire::epoch`): one counter rises at every lock and every change of
  Private mode, kept with the waiting words and with the look under way, compared before either is used.
- **The calendar** is read within the lane's 300 ms; when it has not answered, the sentence goes to the mind (the safe side). Its
  service is started when Resident is switched on, not at the first question.
- **The line** says "Here is Bangalore." (the trip's name as the calendar writes it) and, small, "No AI used". Nothing is sent to a mind.
- **The pipe**: the shell tells Resident `{"v":1,"say":"go","look":N,"text":"..."}` (`Host::go`: Open only, one line, at most 200
  characters, at most one a second, numbered from 2^32 so apart from the looks the app asks for). The words ride on that one line and
  nowhere else: not a command line, not a file, not a log (`Going` holds them in memory for at most 15 s while a Resident starts, and
  `Debug` says nothing of them). The shell then finds the trip as for any look; the answer is written for that number.
- **Resident running**: it is told and brought to the front (`windows::present_app`). **Not running**: it is started as the person's
  own launch is (with the pipe), and told before its first day, so its first picture is already on its way to the trip.
- **In the app** (`Heard::Go`): the light lets go at once (no 1.2 s wait: nobody is watching it let go), nothing is typed twice and
  nothing is asked of the shell. A window that has drawn nothing yet starts with its grains at the window's edges (`Scene::edges`,
  `Stage::arriving`) and comes in as **one movement of 1.6 s** to the trip, so it never shows today's river first; if the answer is
  late the grains gather first, and the trip still takes 1.6 s from the moment it is there. Reduce motion: one 200 ms cross-fade.
  What cannot be timed here is the start of the process: from the key to the names it is that start, the look (a few milliseconds
  to a second) and 1.6 s.
- **Names**: the large name is as the calendar writes it ("bangalore" typed small is "Bangalore"; the other spelling of a city is the
  one the person's own event uses). "York" does not take "New York" (nor Orleans "New Orleans", and so on: `DIFFERENT_FROM`); "City" is
  dropped only for names that are used so (`SHORT_WITHOUT_CITY`: New York), so "Oklahoma City" is not "Oklahoma". An event that could
  not be read is said and hides no coming trip. A place that is out of the picture keeps its name, moved in to the window's edge, until
  its light is out (`labels::SPILL` times its size beyond the edge); no name is cut at the window's edge.

## The film

`cargo run --release -p yantrik-river --example become -- --film out/ --records docs/become/records.json [--every 10] [1280 800 20000]`
writes sixty seconds of stills at thirty a second (`0000.png` to `1799.png`; `--every 10` writes every tenth, for a quick look):
the river (0 to 6 s), the sentence typed in the line (6 to 9 s), Enter and the light gathering ("Looking.", to 11.2 s), the trip coming
in (2.4 s) and at rest with its names (to 15.6 s), the eye travelling once along it from the first day to the last (to 39.6 s), a paper
opened (the eye comes to its lantern, which comes near, and the line says what was opened), the way home (2.4 s) and the river again.
What happens at which picture is `yantrik_river::film` (a pure timeline, tested); the example draws it and puts the words on with the
design's own font. The river in it is the example's own invented day (only its clock is said); the trip is what `yantrik-trip` finds in
the records file.

## Cost

`cargo run --release -p yantrik-resident --example measure` prints the share of one core while the light changes shape, while it
travels in the trip, while the land drifts and when it is still, and then where one picture's time goes (`parts`). The soft light
around the grains is the river's own, made once from a quarter-size copy; the land adds no pass of its own.

Measured on the author's 4-core VM (the `measure` numbers before and after, same machine, same run, 1280 x 800, 20 000 grains):

| | before | after |
|---|---|---|
| flying into the trip and back | 50.5% | 42.7% |
| drifting over the land | 19.0% | 14.1% |
| travelling along the trip | 49.4% | 38.5% |
| the river drifting / travelling (not touched) | 13.7% / 33.1% | 13.9% / 33.0% |

Where it went: one picture of the land is 14 to 16 ms, of which about 5.5 ms no grain changes (the soft light at a quarter size, smoothed
twice, and developing the picture into pixels), 2.3 ms is working out where each grain is, and the rest drawing them. What changed:
(1) the camera of a trip was made again for each of twenty thousand grains, and is now made once for the picture (`Frame::view_for`);
(2) a grain that has arrived is no longer also worked out where it came from; (3) a land (and any change of shape asked for) is drawn 20
a second while it moves and 8 while it drifts, where the river is 24 and 10 (`pace::LAND_*`): what moves on it is slow, and a still of
it is the same whatever the pace. The pictures are unchanged: the stills of the land at rest and in flight are hashed in
`crates/yantrik-river/tests/today.rs` from the code before, and today's river is hashed there as it always was. Copying the picture to
the window is 0.3 ms: not a suspect. A smoother `smooth` was tried and was slower; it is not in.
