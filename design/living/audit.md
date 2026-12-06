# UI audit, 6 Dec 2026

Fable, for Y and Pranab. Every screenshot of a fresh sweep of every screen (nightly
v0.1.0-3458-gaedbca9c, 1280 × 800, test VM), ranked worst first. I looked at all 35 full-size files and the
four contact sheets, and read the code in a main checkout to find causes (branch
`docs/the-problem` at `e215570f`, which is origin/main `aedbca9c`, the nightly's own commit, plus two README
commits; round 1 gave the wrong hash here). The bar is "flawless", so a screen that is merely plain still
gets a line.

Fixes point at slices in `plan.md` (round 2 numbering, S1 to S22). Round 2 changed three things here: the
slice numbers, the wording of line 7 (it called a proposal a decision and implied the resident has a
helper's name), and the section "Found in round 2" at the end.

## The five worst problems

1. **The launcher opens the wrong thing.** Typing "settings" and Enter opens Devices. "network" opens
   Chromium. "system" opens About. "system monitor" opens nothing. "problems" finds nothing, though the
   screen exists. Cause: the grid filters with an unranked substring match over name, id, categories and
   comment (`crates/yantrik-ui/src/wire/launcher.rs::matches`), keeps alphabetical order, and Enter takes
   the first. A ranked search already exists and is not used here
   (`crates/yantrik-shell-core/src/apps.rs::search`). S1.
2. **The two screens that define this OS are its weakest.** Memory is four log lines, one of them a refused
   request to 127.0.0.1. Permissions is `/etc/passwd`, and says nothing about what the resident may do. S11, S12.
3. **The resident's judgment and failures are the loudest content.** The desktop's one sentence is "Dentist
   has its drafts ready, and its summary isn't written yet" (a dentist appointment, 1 of 6 documents read).
   Agents lists three "Couldn't finish" under "Recent results" with the same teal ring as a success.
   Notifications holds 162 items. S2, S15.
4. **There is no shared layout for data, for emptiness or for the screen's edge.** Tables have no columns
   (Packages, Permissions, Devices). Controls sit on top of headers (Downloads, Containers, Packages,
   Permissions, Presentation). Seven header subtitles end in "…". Twenty of 35 screens are an empty state,
   several said three times. Full-screen places end in a dead 64 px navy band with the dock in it, and
   rows are sliced at that band. S8, S9, S13.
5. **Internals are written where a person reads.** A config path in Email's sign-in copy and in Studio's
   side panel, tool ids in Recipes, four floats as a "Personality", a JSON box as "Arcade", "file" as a tag
   on every context row, a Unix prompt path as Terminal's subtitle. S14.

## Every screenshot, worst first

| # | File | What is wrong |
|---|---|---|
| 1 | `p-settings.png` | The person typed "settings" and got **Devices**. Settings, the most-needed screen, cannot be reached by its name. Nothing on screen says the wrong thing opened. |
| 2 | `p-network.png` | The person typed "network" and got **Chromium**: a grey foreign theme, no title bar, one "Mount Everest" shortcut left by a test. The Network app sits unopened in the launcher grid. |
| 3 | `p-system-monitor.png` | The person typed "system monitor", pressed Enter, and nothing opened. The desktop looks back as if nothing was asked. No error, no "did you mean". |
| 4 | `p-problems.png` | "No app or window matches. Try another word." The Problems screen exists (screen 33, `wire/dock.rs:71`) and is not in the launcher's catalogue. A 480 px empty panel for one sentence. |
| 5 | `p-permissions.png` | In an OS whose promise is a trusted resident, "Permissions" shows root, daemon, bin, sys. Every cell is centred on its own width, so UID, Shell and Home zigzag. The search box sits on the tab row. The tabs are red. "ACL" and "Scan path /" are bare jargon. |
| 6 | `p-memory.png` | The headline feature is four grey lines. One is "A past request to 127.0.0.1:7460 was refused". One is "User's name is fresh." in the third person. No people, no sources, no way to correct or forget, and the subtitle is cut: "What is remembered about y…". |
| 7 | `p-desktop.png` | The face of the OS. The sentence is about a dentist's "drafts". Date and time are each shown twice (bar and clock). The ask field is a dark slab across the mountains. "Continue sources.md 2026-12-01-review-of-the…" is a raw folder slug, cut. It says "Hermes Agent" twice: a helper program's name where the resident, Y, speaks. Sixty per cent of the screen says nothing about the day. |
| 8 | `p-agents.png` | Three failures listed as "Recent results", each with the teal ring a success would wear. "Agents" is the window title and, 40 px lower, the page title. One mind row has no name, only "Idle". "00:51" could be a time or a duration. The selected nav row wears a heavy white outline used nowhere else. |
| 9 | `p-packages.png` | A table with no columns: source chip, section, size and state sit wherever the text before them ended. The filter chips are sliced by the header. The "64" badge collides with its label. "Installed" is a state drawn as a button. Footer: "64 upgradable918 packages". |
| 10 | `p-email.png` | First run is a password form. The card runs past the window's bottom, so the buttons touch the edge. Body copy contains `/home/fresh/.config/yantrik/email.json`. A hint in amber reads as an error. The primary is light blue; every other app's is neutral. Provider chips show no selection. |
| 11 | `p-calendar.png` | A month of bare numbers and red dots; no event has a name anywhere. "Nothing scheduled" while the desktop talks about Dentist. Three columns, two of them empty. A lone "‹" with no "›". Today is a 20 px blue square. |
| 12 | `p-notifications.png` | "162 notifications." The newest real items are 18-hour-old failures still offering "Tell it" and "Stop". Buttons start 16 px left of the text they belong to. The last item is sliced mid-sentence at the dock band. Close marks are 6 px crosses. |
| 13 | `p-browser-in-mindview.png` | What an agent's browser looks like to the person: a small white `about:blank` box under "NO TOOL YET · 8:10 elapsed · 0 calls · 0 failed · 0 int…". "Done", with nothing done. The title "Mind View" is dim grey on black. The dock shows it as a letter "M" (no icon art for `mind-view`). |
| 14 | `p-arcade.png` | A games app whose whole body is an empty text box labelled "SPEC — a character or a game, as JSON". A developer tool shipped as an app. "Selected game:" beside a field that selects nothing. |
| 15 | `p-studio.png` | The side panel confesses its configuration: "Backend: placeholder… Write /home/fresh/.config/yantrik/studio.json". The primary button is "Make placeholder", twice. Four numeric fields each with an "×". Seven lines of setup before any picture. |
| 16 | `p-personality.png` | Four floats (0.53, 0.09, 0.17, 0.3) under "Each trait from 0 to 1". "Question ratio" is an internal name. Nothing can be changed and nothing explains what a value does. |
| 17 | `p-recipes.png` | 53 built-in recipes, none ever run, as the whole screen. Steps are tool ids ("set_reminder", "detect_termi…"). The same warning sentence appears on every card at a different x. Each card is two-thirds empty. |
| 18 | `p-containers.png` | "Image to run…" and a disabled "Run New" overlap the status row. A CONTEXT column says "0 running, 0 stopped · podman · file". A fourth column is empty space. Two tab styles in one header row. |
| 19 | `p-devices.png` | Bus chips sit half a row above the rows they label. The search field has no words in it. The first nine rows are identical root hubs. Count chips in five colours that mean nothing. A "9" badge floats above its label. |
| 20 | `p-download-manager.png` | The search row is sliced by the header. Filters are at the bottom of the window. "Add a URL to start downloading" with no place to add one. Subtitle cut: "0 done to…". Pause All and Resume All are live with nothing to pause. |
| 21 | `p-editor.png` | Four rows of chrome before the first line of text. Two tabs both "Untitled". Save in the header and Save As below it. A "Syntax colour" switch in the most prominent spot. A stray scrollbar stub at the bottom left. |
| 22 | `p-documents.png` | A ribbon (Home, Insert, File) from 2007. The page is one shade off its canvas, so the document has no edge. Subtitle cut: "Save gives it…". Footer reads "New document  No file yet". |
| 23 | `p-presentation.png` | The selected thumbnail has an orange ring; orange selects nothing else in the OS. "AI Generate" overlaps the notes header. "Not saved yet" three times, "Slide 1 of 1" three times. |
| 24 | `p-files.png` | The page title is a 55-character folder slug. "Recent in this folder" repeats the folder's only file. "1 items". Preview is drawn disabled. "Your files, in place" explains nothing. |
| 25 | `p-music.png` | "No library folders" said three times (banner, centre, queue). A lit play button, a seek bar and a volume at 80% with nothing to play. A stray square button. |
| 26 | `p-snippets.png` | Two empty states side by side and a third in the footer. Nav rows are centred in a left-aligned rail. "Favorites" here, "colour" in Editor. |
| 27 | `p-image-viewer.png` | A full toolbar (zoom, rotate, flip) and a next arrow with no image. "No image open" as title and as body. An unlabelled square between Slideshow and Describe. |
| 28 | `p-bond.png` | Reached as "bond", titled "Interaction history". One sentence, then the same two numbers again in a card. Eighty per cent empty. |
| 29 | `p-system.png` | Typed "system", got About (see 1). Same screen as the next row. |
| 30 | `p-about.png` | A gold serif wordmark in a typeface used nowhere else. Rows are 45 px tall for one value each. The last card is sliced at the dock band with no hint it scrolls. "AI-native desktop shell" in the smallest type on the screen. |
| 31 | `p-launchpad.png` | The best shell surface, and still: "Mind View · Browser" under RUNNING as a letter tile, unexplained blue dots on some icons, "Skills" beside "Snippets" beside "Studio" with look-alike purple tiles, and the footer's four unlabelled power icons. |
| 32 | `p-spreadsheet.png` | Selection and the formula bar are green; attention is blue everywhere else. Named "ySheets" in the header and "Spreadsheet" nowhere. Otherwise sound. |
| 33 | `p-weather.png` | Closest to good. The CONTEXT rail says "9°C, Overcast · file" and "Updated just now · file". "Visibility —". An unlabelled percentage column. Ten identical "9°" clouds as the hourly row. |
| 34 | `p-notes.png` | The best app. Its list is five near-identical "Week summary" notes an agent made, one showing raw `**`. Titles are cut. A "Refresh" button in a notes app. |
| 35 | `p-terminal.png` | Sound. The subtitle and the tab are both "/". Footer hints are fine. |

## What repeats (the system's faults, not one screen's)

- **Two grounds.** App windows are navy (`bg-deep #0b121c`); the bar, the dock, chat and the OSD are a
  charcoal (`dock-bar`, `chat-panel`, `osd-bg`, `#101417` / `#151a1e`). Side by side they read as two products.
- **Letter-spaced capitals as section labels** (DEVICE, RUNTIME, CONTEXT, NEXT, NOW PLAYING, YOUR LIBRARY)
  at four sizes and three trackings.
- **Three selection styles:** a white outline (Agents), a blue fill (Snippets, Packages), an orange ring
  (Presentation), plus a green cell (Spreadsheet).
- **The third column ("CONTEXT / NEXT", `AgentRail`)** is meant to be what the resident knows. On screen it
  repeats the header with the word "file" after it. It never shows a source.
- **Disabled controls drawn anyway** (Slideshow, Describe, Preview, Run New, AI Logs, Pause All).
- **A blue dot, a teal ring, a green dot and a red dot** all appear as status with no legend.
- **No screen shows what the resident did.** There is a line in the conversation after an approval and a
  log file (`mind-audit.jsonl`). Nothing on the desktop or in an app is a receipt. This is now the centre
  of the design: S3, S6, S7, S16, S17.

## What is already good and should be kept

The one true line's typography and gold tick. The dock's shape and place. Notes' three-pane structure. The
neutral primary button. The launcher's grid. Weather's numbers. The kit's `AppHeader` as the one title bar.
None of these need redesign; they need the rest brought up to them.

## Found in round 2 (from the code at `e215570f`, not from the screenshots)

- **The shipped code calls the resident "Pi".** `components/one_true_line.slint` (comments, l.2, l.9,
  l.92) and `crates/yantrik-design-tokens/slint/one_line_tokens.slint` (`pi-gold`, l.11). Pi is a helper
  program. S6 renames the token and the comments.
- **Nothing in Notes says a helper wrote a note.** The list holds "Week summary" notes an agent made
  (line 34 above) and they look like the person's own. The note's `.meta` sidecar has no author. S17.
- **Email keeps one draft.** A helper's `compose` fills the one composer
  (`apps/email/src/update/compose.rs` l.57). I did not run it; if it takes the place of a message the
  person was writing, that is a fault to fix first. S17.
- **A card covers the windows it is about.** The shell is one fullscreen window, and a card brings it in
  front of every app (`crates/yantrik-ui/src/card_front.rs`); the windows come back when nothing waits.
  By design, and the cost is stated in that file. Not a fault, but a person deciding about a window
  cannot see it while deciding.
- **Two comments disagree about the theme.** `frameworks/yantrik-app/src/theme.rs` says an open app keeps
  its look until it is next started; `watch.rs` says the theme is applied live, and the code does apply
  it (`cx/persisted.rs` l.153). The first comment is stale.
- **Super+Y is taken.** It asks Y about the window in front (`config/labwc/rc.xml` l.328). Not a fault;
  it matters for Hold Y's key (call 3 in `plan.md`).
