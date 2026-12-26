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
travels in the trip, while the land drifts and when it is still. The soft light around the grains is the river's own, made once from
a quarter-size copy; the land adds no pass of its own.

## The name in light (#1989, the install's wait)

The copy is the longest wait of the first meeting, and the installer knows the name. So the progress bar is the name: the grains
of the river come to rest in its letters from left to right, exactly as far as the install is. `name-in-light.png` is the sketch
(`name_light.py`); `name-sheet.png` ("Maya") and `name-sheet-long.png` ("Maya Venkataraghavan") are this, twelve stills from 0 to
100 %, written by `cargo run --release -p yantrik-river --example name -- out/ "Maya"` and turned into a PNG by `ppm_to_png.py`.
`... --example name -- out/ Maya 1280 800 --load` says what a picture costs at the install's pace.
`name-against-the-sketch.png` is the sketch's 100 % still beside ours at full size (`name_against.py`); `name-sheet-install.png` is an
install of 90 s (20 % at 10 s, 55 % at 50 s, 75 % at 60 s, 93 % at 65 s, 100 % at 90 s, #1990) played through the installer's own
`Light` by `cargo run --release -p yantrik-install-light --example install -- out/ Maya`: twelve stills by time, so that the pauses
and the jumps are seen. The magenta line on each still is 0.80 of the height (round 5): everything written begins there or below.

Round 2 (what is different from the first writing):

- **Thin letters:** Inter has no light face, so the cover is thinned (`yantrik_written::thin`, an exact distance from the edge) to a
  stroke of 7 % of a capital (never by more than half of a stroke a font has already, so that a thin script is not lost).
- **A line of light, bright and deep:** most grains on the edge (weight to the power 1.8), near white-gold at rest, and the picture
  of the glow in three radii (`Look::NAME`, `yantrik-river::glass`): close by, about 28 pixels, and widely and faintly out to 100.
  The ground in the letters stays dark. A scene chooses its `Look`; the river and the trip are `Look::TODAY` and are drawn to the pixel
  as before (`tests/today.rs`, `tests/trip.rs`).
- **The water** gives back about a third, broken by small waves that stand still, and is gone before the two lines of text.
- **100 %:** `bloom` (the name comes up by a third within 0.35 s and settles 8 % above what it was by 1.2 s); 3 % of the grains are
  dust off the letters that sinks into the water meanwhile; then nothing moves. `Writing::whole` says so. "Welcome. Your computer is
  ready." comes in with it (`Light::welcome`).
- **The Installed screen waits for the name:** the countdown of 10 s begins when `Light::whole` (the shell sets `InstallLightState.whole`),
  the buttons come with it. Once the install says 100 the pace brings what is left of the writing to the end within 5 s (`FINISH_BY`),
  the swell is 1.2 s, and the screen steps on after 8 s whatever the light does: nobody's restart is held longer than 8 s.

Round 3 (seen beside the sketch in `name-against-the-sketch.png`):

- **The reflection** is the name's own grains again, mirrored about the waterline and squashed to 0.42 of the height, crisp, bent
  sideways by small waves that stand still, dimmer than the name and fading downwards, gone by 0.81 of the height
  (`Written::mirror`, drawn by the river's `scatter`; 55 % of the grains, brighter each, to keep the load). The glow's own copy of the water
  is only `Look::NAME.water` = 0.16 now. Tests: `tests/name_water.rs` (the M's top corners are in it, edge contrast at least half the
  sketch's 3.10, nothing under 82 %).
- **The waterline:** one thin faint blue line, brightest in the middle, laid over the finished picture on its few rows
  (`River::waterline`); it comes with the first letter (`Written::appeared`).
- **The ground** is bluer (`Look::ground`), within 4 of the sketch's mean in each channel at the four corners and under the letters
  (the band 744 to 792 of 800 rows, 320 to 960 across).
- **Thin strokes** (under about 3 px at 1280 wide, a long name's): one line along the middle of the stroke, no edge beside it
  (`written/thin.rs`).
- Today's river and the trip are unchanged (`ground` and `line` are 0 in `Look::TODAY`).

- **The light** (`yantrik-river::written`, pure, seeded, no clock): `Written` is built from a picture of the word (width, height,
  one byte of cover a pixel) and a seed: 20,000 points, most on the edge of the letters, a few inside, each with its turn along the
  word, softly spread. The grains of `Scene::written` leave the slow band in an arc as the share passes their turn and settle; the
  freshly settled are warm for a moment. At 0 there is only the band, at 1 every grain rests and nothing moves. A grain whose turn has
  not come is not touched by the share, so going to a later share never jumps (tested). `Writing` keeps the share and ignores a
  smaller one, and goes back to the band in 1.2 s for an error. Reduce motion: the letters fade in from left to right (from right to left for Hebrew and Arabic, round 4), no flight.
  The water is the river's own, and round 2 changes how much of it the name gives back.
- **The word as a picture** (`yantrik-written`): shaped by parley (the text engine Slint itself uses), drawn by swash, the design
  tokens' font (Inter) first and the system's fonts after it. Never glyph by glyph by hand. A glyph no font has: no picture. Longest
  side 62 % of the width and 50 % of the height, smaller letters until it fits, under a height of 60 the first name alone, nothing typed is
  "Yantrik". A name that would be cut (over 40 characters, or a letter under more than 4 marks) is its first word; when that is too
  much too, there is no light (round 4).
- **What the installer needs** (`yantrik-install-light`, no window): `Light` shapes the name, eases the share (at most 4 % a second,
  never ahead of the installer's own), draws the picture and says the line under it ("38% · copying the system · about 1 minute
  left"; the time only after 15 % and growing at most 0.25 s for each second). A screen reader is told one text, each tenth.
- **In the installer** (thin): `wire/installer_light.rs` owns the thread (12 pictures a second, never the UI's; a picture the screen
  has not taken yet is skipped); `components/installer_light.slint` is the picture and the two lines. `installer.slint` changes only
  where it must: the old bar and list of stages are not shown while the light is on, and the Installed screen's controls stand at the
  bottom. The control surface's `installer.progress` is unchanged. An error takes the light back to dust and the screen is the
  Review screen with its message and buttons as before.

Round 4 (never in the way). Every decision is in `yantrik-install-light` and tested there; `wire/installer_light.rs` is the wiring.

- **The progress is never gone.** The title and the percentage on the light are the screen's own, from `install-progress`
  (`installer_light.slint`), whether the light is on or not; the light only adds what follows the percentage (`Light::tail`).
  `InstallLightState.on` is set by the first picture that reaches the screen (not when the thread starts: the shape of a name may
  take seconds on a cold font cache), and goes off when the thread ends or panics (`Guard`, from `Drop`) and when the shell's timer
  finds no new picture for 3 s (`gate::Lamp`); then it stays off for this install. `River::develop` draws on its own thread when the
  system gives no helper (`River::without_helper` is the same picture to the pixel).
- **A brake** (`brake.rs`): after a picture the light rests three times as long as it took (a quarter of a core at most), at nice 19 (nice 5 since round 5),
  at 1280 by 800 at most (`size_for` scales the window's shape down; the screen scales it up); ten pictures in a row over 250 ms
  end it for this install.
- **Words on the light are light** (`ink.rs`): `#f4f7fb`, `#d2dbe6` and `#ffdca4` whatever the theme is (the light theme and both
  high-contrast ones included), held to 4.5 : 1 on the brightest 24 by 14 pixel ground behind the lines under the name, measured
  over an install and an error by a test.
- **Memory** (`gate::enough_memory`): under 600 MB `MemAvailable` (or `/proc/meminfo` unreadable) there is no light. The picture is
  let go when the screen goes back below the install (`changed step`) and when the light goes off.
- **Reduce motion with a name no font can write:** the river stands still.
- **The Installed screen's words** have their own place (`words`); the light's two lines keep above them, and the picture goes up with
  them when they would touch (`arrange.rs`, at most 0.2 of the height). `yantrik-ui-kit/tests/installer_light.rs` renders the
  screen at 1280x800, 1366x768, 1024x768 and 800x600, with and without the note, at text x1 and x1.25. Where there is room (1280x800
  without a note) the lines are at 0.80 of the height (0.72 before round 5).
- **Long names:** the first word when something would be cut, no light when that is too long; the ink is at most half the height too.
  **Arabic and Hebrew** are written from the right (`Written::new_in`, `yantrik_written::rtl`).
- **Installing again:** each light has a number (`gate::Epoch`); what an older one posts to the screen is ignored.

Round 5 (a busy machine, and the words off the reflection). The loop of the thread is now `yantrik-install-light::drive`, with the
clocks, the sleep and the screen lent to it (`Env`), so that it is tested with made-up clocks; `wire/installer_light.rs` only lends them.

- **The light stays on when every core is busy.** The thread draws at nice 5 (`brake::NICE`; at nice 19 one picture was 1.8 s of wall
  and the lamp called it dead at 3 s; nice 10 gave 1.5 pictures a second, nice 5 gives 4) and the name is shaped at the normal priority
  (`SHAPING_NICE`). A picture is measured by the thread's own processor time (`CLOCK_THREAD_CPUTIME_ID`), for the rest and for "ten slow
  pictures". The lamp's 3 s are counted from the end of the rest (`Lamp::resting`), and a picture that waits to be shown is alive
  (`Lamp::posted`). Test: the real loop on a machine where every picture takes ten times its processor time.
- **The words are below the reflection.** The title stands at 0.80 of the height (`arrange::TITLE_AT`, it was 0.72); the reflection is
  lit down to 0.77 (a test renders "Pranab", "Ana", "Björg", "Maya" and a long name, and finds no lit pixel in the rows of the words,
  on the wait screen and, with the light moved up, on the Installed screen). When the Installed screen's words come up to the title,
  the title goes up and the picture with it (at most 0.2 of the height, so the name stays in it); the picture itself is as it was.
- **The brake counts both sides.** The screen says when a picture has been painted (the window's `rendering-notifier`; without one, the
  UI thread's turn that set it) and how long the UI thread took; the rest is three times the light's own time and that together. It is 3
  or 4 pictures a second while putting a picture on the screen costs 54 ms (#2004), and speeds up by itself when that falls.
- **Reduce motion:** a picture that is the same to the pixel as the last is not sent again (`Light::same_as_before`).
- **A name with no first word that can be written** is the plain progress, with no light (it was the band of dust, with no name).
- **`words-top`** is a binding on the words' place in the window and follows a resize of it.
- **Shaping that hangs:** the shell's timer puts the light out, and ends, when no first picture has come in 20 s.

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

Polish 1 (#2010; point 6, handing the picture over through `yantrik-paint`, waits for #2006). Every decision is in `yantrik-install-light`; `wire/installer_light.rs` and the `.slint` files only lend and show.

- **The brake sees the painting on every renderer.** The installer's disc uses Slint's software renderer, which refuses the rendering
  notifier, so the UI thread's 54 ms a picture were not counted (11.8 pictures a second and 63 % of a core, against 3.8 and 20 % when
  told). The notifier is gone. Each time the UI thread takes a picture it reads its own processor clock (`CLOCK_THREAD_CPUTIME_ID`);
  what it used since the last picture is the cost (`screen::Meter`), on any renderer. It is the UI thread's whole use between two
  pictures, so it counts a little more than the painting, never less; the first picture has none to count from.
- **The name glides.** When the Installed screen's words come, the title and the picture go up (about 30 px at 1280 x 800) over 0.6 s,
  `ease-in-out`, with the swell; with Reduce motion a plain change (`glide::millis`, set as `InstallLightState.glide-ms`).
- **A picture at a time.** The light waits, without a limit, until the UI thread has taken the last picture (`screen::Handover`): the 2 s
  after which another 4 MB picture was handed over to a stuck UI thread are gone.
- **The helper thread's half is in the sum.** The river's helper thread reads its own clock around its half of the drawing
  (`River::helper_cpu`, told once); the light adds it to its own thread's time (`brake::worked`). The pictures are not touched.
- **The pointer** is the arrow all through the install: a `TouchArea` with `mouse-cursor: default` under the screen's controls while the
  step is 4 or more, so the hand of "Erase disk and install" is not left behind.
- Stills at rest, today's river and the trip are unchanged to the pixel (the river's and the light's tests that hash them pass).
