# Build order: Hold Y and the living design system (round 2)

Fable, 6 Dec 2026, for Y. Twenty-two slices a Sonnet coder can take one at a time. Code facts are from
the main checkout at `e215570f` (branch `docs/the-problem`: origin/main `aedbca9c`, the
nightly's commit, plus two README commits), read on 6 Dec; nothing there was changed. The design is
`concept.html`, the reasons are `audit.md`, the answers to the critique are `changes.md`, and every
frame as rendered is in `frames-round2\`, all beside this file.

## The design in one paragraph

Hold the gold Y, and every window of ours dims except what Y wrote, changed or prepared today, which
stays lit where it is, with its time. Above the Y stands the list of those things, each with its
take-back, and the last line says what left this machine today. At rest the same gold edge marks Y's
work in every app, and each edge opens to its source. Nothing on screen moves unless real state changed.

Three rules carry it: **one ink** (white is yours, a gold edge is Y's), **hold Y** (hold to look, slide up
and let go to keep it open, take any line back), and **honest motion** (the table in `concept.html`).

The resident is Y, the gold Y tile. Pi, Hermes Agent and Yantrik Mind are helper programs. A helper is
named only where it acts: on a card's "Asked by" row and in a source popover.

## Rules for every slice

- **Size.** `tools/xtask` reports files over 600 lines and fails files over 1,200 unless they are in
  `tools/xtask/architecture-baseline.txt`, which may only shrink. A slice that touches a file over 600
  leaves it shorter. New files stay under 600. Check: `cargo run -q -p xtask -- check-architecture`.
- **Reuse.** New visual pieces go in `crates/yantrik-ui-kit/slint/` with a re-export shim in
  `crates/yantrik-ui-slint/ui/components/`, and are used by name everywhere. No copies in an app.
- **Design lint.** `cargo test -p yantrik-ui-kit design_lint`. Its baseline only shrinks.
- **The seven checks** (end of `concept.html`) on the test VM at 1280 × 800 before a slice merges.
- **Pictures.** A fixed scene through the headless runner
  (`cargo run --manifest-path tests/ui-preview/Cargo.toml --profile fast -- target/<name>.png 1280 800 <scene>`)
  and the real machine through `scripts/screen-survey.sh --only shell|apps --out <dir>`. Both go on the PR.
- **A mind can see it too.** Anything new the desktop shows is also in `describe shell` (`yos screen`),
  so the VM check can assert on words and numbers, not only on pixels.
- **Data before pixels.** No slice draws a thing whose data another slice has not landed.

## What exists and what does not

| Exists today | Where |
|---|---|
| The clock, the one sentence, its gold tick and buttons | `components/one_true_line.slint` (tick at l.93), `crates/yantrik-ui/src/one_line.rs`, redrawn from `wire/for_you.rs` |
| The gold Y at the dock's end, a click opens the companion, a dot when a card waits | `components/grounded_dock.slint` l.557–584; `DockBtn` has `pointer-event` |
| Every app answers `app.describe`, `app.act`, `app.explain` on a socket; the shell calls it | `frameworks/yantrik-app/src/control.rs` l.662–781; `crates/yantrik-ui/src/app_glance.rs`; `control_approvals::surface_address` |
| A shell setting pushed into every open app window's Slint globals (the theme) | `frameworks/yantrik-app/src/window.rs` (`apply_theme`), `cx/windows.rs` l.108; it arrives by a 2 to 10 s file poll (`watch.rs`) |
| Who invoked an action: the person or a helper | `frameworks/yantrik-app/src/intents.rs` l.36 (`Origin::Surface { agent }`) |
| The log of every action a helper ran unasked | `crates/yantrik-ui/src/mind_mode.rs` l.1604 (`AuditEntry`), `audit_store.rs` |
| The record of every asked action and its decision | `crates/yantrik-ui/src/approvals.rs` (`Card` l.566, `record_line` l.1303, `REQUEST_TTL` 120 s l.57) |
| Mail asked about in every mode, the whole mail on the card, sent only after the press | `crates/yantrik-companion-tools/src/outward.rs`; `crates/yantrik-ipc-transport/src/always_asked.rs` l.52 |
| The shell comes in front of the windows for a card and hands them back | `crates/yantrik-ui/src/card_front.rs`, `windows.rs` (`raise_shell`) |
| Who created a calendar event; the creator may remove it | `crates/yantrik-ipc-contracts/src/calendar.rs` l.151 (`creator`), `apps/calendar/src/ownership.rs`, `delete_own_event` |
| Email `compose` fills a draft and never sends; one local draft file | `apps/email/src/intents.rs`, `apps/email/src/update/compose.rs` l.57, `update/drafts.rs` |
| Open `- [ ]` items of a note reach the agenda; an event is linked to a note | `crates/yantrik-brain/src/agenda/notes_dir.rs` (`parse`), `agenda/triggers.rs` l.79 |
| Promises, as the companion's own commitments | `crates/yantrik-brain/src/agenda/gather.rs` l.78 (`wm_commitments`) |
| The meeting brief, matched by the people on the invitation | `crates/yantrik-companion/src/meeting_brief/` (`emails.rs`, `notes.rs`, `promises.rs`), `components/meeting_brief_panel.slint` |
| Prepare for me: job, folder, "Ready for" notice | `crates/yantrik-companion/src/prepare/`, `crates/yantrik-ui/src/prepare_work.rs`, `services/notifications-service/src/prepared_notice.rs` |
| Where the helpers' account connected, counted | `crates/yantrik-egress/src/ledger.rs` |
| Windows of the shell's own above the apps (volume pill, capture bar) | `config/labwc/rc.xml` l.717–734, `crates/yantrik-ui/src/wire/osd.rs` |
| Every open window with its app id | `crates/yantrik-ui/src/toplevel_watch.rs`; ours are `yantrik-*` (`rc.xml` l.701) |
| The bar's network mark has an offline state | `components/bar/network_indicator.slint` |
| Kit: AppWindow, AppHeader, AgentRail, YButton, YSegmented, YInput, YEmptyState, YListItem, YSidebar, YTabs, YPopover, YIndicator | `crates/yantrik-ui-kit/slint/` |

| Does not exist | Slice |
|---|---|
| A receipt: one record of a done thing with its object and its take-back | S3 |
| "What left this machine today" as one sentence; per-day counts in the ledger | S3 |
| A note's line read as a promise to a person, with a time | S4 |
| One person across Calendar, Notes and Email | S5 |
| `YInk`, `YReceiptRow`, the Ember diamond, `InkTokens` | S6 |
| `app.reveal`, the `Reveal` global, a window that dims itself | S7 |
| The hand; a hold on the Y; the latch | S16 |
| Who wrote a note; an author on a draft; a second draft slot in Email | S17 |
| "Next" rows on the desk; the brief under the sentence; the word Offline | S18 |
| A reply drafted from a promise; the card's rows as drawn | S19 |
| A table in the kit; a gallery that is compiled in CI | S8, S21 |

## The slices

### S1. The launcher opens what was typed (with a coder, issue #1541)
Unchanged from round 1, except its one word: on no match the panel offers "Ask Y about “<query>”".
- **Files.** `crates/yantrik-ui/src/wire/app_grid.rs`, `wire/launcher.rs`, `crates/yantrik-shell-core/src/apps.rs`,
  `components/app_grid.slint`.
- **Check on the VM.** Type settings, network, system, system monitor, problems, about, files, images,
  software: the sweep log's `screen:` / `windows:` line names the app typed, nine of nine.
- **Built or to build.** To build.

### S2. The line tells the truth (was S5)
- **Do.** (a) `services/notifications-service/src/prepared_notice.rs`: set `useful_until` to the event's
  start and add the `OpenSummary` action when `summary.md` exists. (b) `crates/yantrik-ui/src/one_line.rs`
  (478): the subject from structured fields, so a title holding "in 10 minutes" is not repeated; "is in N
  minutes" inside the brief's window; "and I am getting it ready" while a job runs. (c)
  `crates/yantrik-brain/src/agenda/triggers.rs`: reproduce why a dentist appointment got a prepare job and
  "1 of 6 documents"; failing test first; no job for an event with no note, no other person and no open
  item. (d) The Continue chip says a note's or a file's title, never a folder slug
  (`components/desktop_home.slint`, `crates/yantrik-bench/src/recent.rs`).
- **Check on the VM.** A bare "Dentist tomorrow 15:00" produces no job and no "drafts" sentence. An event
  linked to a note with open items produces "X is at 10, and your notes are ready." after the job.
  `yos screen` holds no "…" and no date-slug in the desk's text.
- **Built or to build.** The line is built; these four corrections are to build.

### S3. Receipts: one record, and what left the machine (was S6, the data half)
- **Do.**
  1. `crates/yantrik-ui/src/receipts.rs` (new, under 600): one append-only record per done thing: time,
     the helper (as claimed and as verified), app, action, the object (kind, id, label), the card's id if
     one was pressed, the take-back (app, action, arguments) or "cannot", and its state (done, sent, taken
     back at). Kept as the audit is kept: its own private folder, `0600`
     (`audit_store.rs` is the pattern).
  2. Written in three places, by one function: where an unasked action is logged (`mind_mode.rs`, beside
     `AuditEntry`), where a grant is spent (`approvals.rs`, beside `record_line`), where a prepare job ends
     (`prepare_work.rs`).
  3. The object. `app.act` already answers with `result`. An action that makes or changes one thing
     answers `{"object": {kind, id, label}, "take_back": {action, args}}`. First: Calendar `add_event`
     (take-back `delete_own_event`), Notes' write (take-back: to Trash). Email follows in S17.
  4. `take_back(id)`: the shell presses the app's take-back action with its own press (`app.press`, as a
     brief row opens a mail today) and marks the receipt on the app's confirming reply. It is the person's
     press, so it needs no card.
  5. `left_today`: a pure function over today's spent `send_mail` grants and the egress ledger, which
     gains a count per day (`crates/yantrik-egress/src/ledger.rs`). It returns the sentence: "Nothing.",
     "1 email, to Priya. You allowed it.", "…and 9 connections to your model, at ollama.com."
  6. `describe shell` publishes `receipts_today` and `left_today`.
- **Unknown to settle first.** The companion's own tools do not cross `app.act` (prepare writes files,
  `email_send` goes to the mail service). Find each place they change something and write the receipt
  there, or the record has holes.
- **Check on the VM.** With an agent token: `add_event`; `yos screen` shows one receipt with its object and
  take-back. `yos act shell take_back id=…` removes the event and the receipt says so. A send through the
  companion's card gives `left_today` "1 email…"; a day with none gives "Nothing.". Unit tests for
  `left_today` over a table.
- **Built or to build.** The two logs are built. The record, the object, the take-back and the sentence
  are to build.

### S4. A note's line becomes a promise (new; the scene cannot start without it)
- **Exists.** `notes_dir.rs::parse` returns a note's unticked `- [ ]` items; the agenda links an event to
  a note; promises exist only as the companion's own commitments (`wm_commitments`).
- **Do.** `crates/yantrik-brain/src/agenda/promise_from_note.rs` (new). For each open item: a plain-code
  first pass (a verb of giving and a name: "send, give, tell, email, bring <Name> …", an optional "by" or
  "before" with a time or the linked event's word). A model confirms it only when one is set up on the
  machine. The result is an agenda item of kind `promise` with its source (note id and item index), the
  person (S5), a due time (the linked event's start for "before the review") and `inferred = true` until
  the person presses Right. It writes a receipt (S3). It is marked kept when the reply goes (S19).
- **Files.** The new file, `agenda/notes_dir.rs` (the item's index), `agenda/store.rs` (the fields),
  tests beside them.
- **Check on the VM.** Type "- [ ] send Priya the pump quote before the review" into a note with `wtype`
  and save. Within 5 s `yos screen` lists a promise to Priya, due 10:00, inferred. "- [ ] buy stamps"
  gives none. A ticked item gives none. A table of 12 lines as unit tests.
- **Built or to build.** To build.

### S5. One person across Calendar, Notes and Email (new)
- **Exists.** The meeting brief matches mail, notes and promises to the people on one invitation, inside
  its own sections. Calendar attendees carry a name and an address.
- **Do.** `crates/yantrik-brain/src/people.rs` (new): a small local table (id, names, addresses) built
  from calendar attendees and the correspondents the mail service already lists. A first name in a note
  matches a person only when exactly one person seen in the last 90 days has it. Two Priyas means no
  match, and then no draft is made: the promise reads "to Priya" and asks who. The meeting brief moves to
  this matcher, so there is one, not two.
- **Check.** Fixtures: one Priya gives a match with her address; two give none. `yos screen` shows the
  matched person on the promise. Unit table.
- **Built or to build.** To build.

### S6. Ink in the kit (was S2, parts 1, 3, 4 and 6)
- **Do.**
  1. `crates/yantrik-design-tokens/slint/ink_tokens.slint` (new, `InkTokens`): edge 2 px, held edge 3 px,
     gap 12 px, desk gutter 26 px, dim 0.35, hold 250 ms. `OneLineTokens.pi-gold` goes; the tick in
     `one_true_line.slint` l.93 names `Theme.presence`; the comments there say "Y's words".
  2. `crates/yantrik-ui-kit/slint/y_ink.slint` (new, `YInk`): a leading edge, solid or dotted; the words;
     a source line; a `when` text that is the block's own time; `pressed` opens the source popover
     (`YPopover`). It replaces round 1's `YPiBlock`.
  3. `crates/yantrik-ui-kit/slint/y_receipt_row.slint` (new, `YReceiptRow`): time, sentence, app as a
     word, Take back; the states done, cannot, taken back.
  4. `y_indicator.slint`: "needs you" is a diamond with a word. The dock's dot on the Y becomes it.
  5. `crates/yantrik-ui-kit/src/design_lint.rs`: rule `ink` (round 1 called it `gold`). `Theme.presence`
     may be named only by the components in the rule's own list: `y_ink`, `y_receipt_row`,
     `one_true_line`, the dock's Y, `yantrik_mark`, the hand. Existing hits go in the baseline.
  6. `tests/ui-preview/ink_reference.slint` and a scene `ink-reference`: `YInk` solid, dotted and held;
     `YReceiptRow` in each state; the diamond.
- **Check.** The lint and the architecture check pass. The scene's PNG is on the PR. On the VM the desk
  and the dock look as before, except the diamond (two screenshots).
- **Built or to build.** Built: `InkTokens`, `YInk`, `YReceiptRow`, `YDiamond` (the Ember diamond; `YIndicator` and the dock's Y wear it), the `ink` lint rule, the `ink-reference` scene (`design/living/evidence/s6-ink-reference.png`). Not yet used by an app: S7 onward put `YInk` on screens.

### S7. The reveal: every app can dim itself (new)
- **Do.**
  1. `crates/yantrik-ui-kit/slint/reveal.slint` (new): a global `Reveal` with `on`, the list of object ids
     that are Y's today in this app, and `rest` (1.0, or `InkTokens.dim` while on).
  2. `app_window.slint`: the content's opacity follows `Reveal.rest` unless the app says it dims by row.
     The header shows "n from Y today" or "Nothing from Y today" in the place of its controls. A kit row
     takes `inked`; a row that is not inked dims, and one that is does not.
  3. `frameworks/yantrik-app/src/control/reveal.rs` (new): the method `app.reveal {on, since, ids}`,
     answered by the framework for all 19 apps beside `app.describe` (`control.rs` is 2,291 lines and only
     shrinks: the new arm calls into the new file). `Window::apply_reveal` in `window.rs` sets the global,
     and `cx/windows.rs` applies it to every window, as `apply_theme` is applied. Only the shell's own
     press may call it, as with `shell_only` actions: a helper must not be able to dim a person's window.
  4. `crates/yantrik-ui/src/reveal.rs` (new): on and off. For each open window of ours
     (`toplevel_watch`, `FRAMEWORK_APPS`) it calls the socket, each on its own thread with a 200 ms limit,
     and passes that app's object ids from today's receipts (S3). The shell's own screens set the same
     global in-process.
- **How an app knows what Y wrote.** For the reveal: the shell tells it, by object id, from the receipts.
  For the edge at rest: the app's own record (Calendar's `creator` today; Notes and Email in S17).
- **Unknowns to settle first.** (a) The cost of animating opacity over a whole content tree on the
  software renderer (`SLINT_BACKEND=winit-software`). Measure one fade at 1280 × 800 on the VM; above
  32 ms a frame, the dim is a cut on that backend. (b) The kit uses `opacity` on leaves today
  (`app_tile.slint`); confirm a parent with many children draws right on the software renderer.
- **Check on the VM.** Notes, Calendar and Weather open. A test action turns the reveal on: all three dim,
  each header shows its count, and Weather says "Nothing from Y today". Off: all three are back. From the
  call to the last window dimmed: under 150 ms plus one frame, from the log's timestamps.
- **Built or to build.** To build. The socket, the client and the per-window global hand-off are built.

### S8. A table in the kit; Software on it (unchanged)
`crates/yantrik-ui-kit/slint/y_table.slint` (new, `YTable`) and `y_footer.slint`.
`ui/package_manager.slint` (1,116) moves its rows onto `YTable` and ends under 600. The filter becomes the
header's `YSegmented`. Drawn in `concept.html`, frame Software: "64" once, one primary, the selected row
carries its own action, no detail pane. **Check:** every row's Size ends at the same x; nothing overlaps
the header; the seven checks. **To build.**

### S9. Permissions and Devices on the table; the dead band; honest subtitles (unchanged)
`ui/permission_dashboard.slint` (1,781) and `ui/device_dashboard.slint` (1,360) move to `YTable` and split
one file per tab. In `ui/app.slint` a full-screen place stops painting at the dock's band and a scrolling
column fades its last 14 px. `app_header.slint` (549): a subtitle that does not fit is dropped, never cut.
**Check:** `screen-survey.sh --only shell`: no "…" in any header; no row sliced at y 736. **To build.**

### S10. Calendar (unchanged in scope)
`ui/calendar.slint` (998) and `components/month_grid.slint`: event titles in the month's cells (two, then
"and n more"); today marked with the accent; both arrows beside the month's name; the day column lists
the day's events with `YInk` lines under one; the third column goes. Drawn in `concept.html`, frame
Calendar. **Check:** an event made on the VM is readable by name in the month and in the day. **To build.**

### S11. Memory (unchanged in scope)
Data first: `MemoryItem` gains source, used-in and confirmed or worked-out, from the fields the bridge
already returns (`wire/callbacks.rs` l.447–489, `memory_rows.rs`); machine notes are filtered out. Then
`ui/memory_browser.slint` (176) becomes three panes on `YSidebar`. The groups are the three kinds the data
has (a fact, something that happened, how to do something) and "To check". The title's second line is
"What this computer knows about you. Kept on this machine." Correct and Forget each leave a receipt.
**Check:** no row on the VM mentions an address, a port or "User"; Forget removes the row and writes a
receipt. **To build.**

### S12. What Y may do (unchanged; was "What Pi may do")
Permissions opens on the resident, not on `/etc/passwd`: the modes (`mind_mode_menu.slint`), what is
allowed for this session (`session_allow_row.slint`), and what ran without asking (`AuditEntry`). The
Unix tables stay as later tabs. **Check:** changing the mode here changes the bar's chip. **To build.**

### S13. One empty state, no dead controls (unchanged)
`AppHeader` actions gain a visible-when condition. One `YEmptyState` per window with the one action that
ends it. Music, Snippets, Image viewer, Downloads and Containers lose their second and third copies.
**Check:** the survey of an empty machine shows one empty message per window and no greyed button.
**To build.**

### S14. Words (unchanged)
No paths, ids, floats or config keys in a sentence a person reads. Email setup and Studio lose their file
paths. Recipes shows steps through `wire/step_words.rs`. Personality says its traits in words or leaves
the launcher. British spelling throughout. **Check:** grep the survey's `yos screen` text for `/home/`,
`.json`, `_` inside a word and digits after "0."; zero hits. **To build.**

### S15. Agents and Notifications (unchanged)
A failure is not a result: "Recent results" lists finished work; what stopped goes under "Stopped" with
what it tried, where it stopped and one next step. One title. Notifications groups a helper's repeats and
retires "looks stuck" when the run has ended. **Check:** after three failed runs on the VM, Agents shows
none of them as results and Notifications shows one group. **To build.**

### S16. The hand (new)
- **Do.**
  1. `crates/yantrik-ui-slint/ui/hand_window.slint` (new; its window title is "Yantrik Hand") and
     `crates/yantrik-ui/src/wire/hand.rs` (new), made the way `wire/osd.rs` makes the volume pill. A labwc
     rule after the capture bar's in `config/labwc/rc.xml`: no decoration, not in the taskbar or Alt+Tab,
     always on top, `AutoPlace policy="cursor"`, `MoveToEdge direction="down"`, `MoveRelative y="-72"`.
     So it stands centred on the pointer, 8 px above the dock.
  2. The hold. `DockBtn` in `grounded_dock.slint` gains `held(bool)` from its pointer-down and pointer-up
     and one 250 ms single-shot. A release before that is still `clicked`, which opens the companion. A
     release with the pointer more than 24 px above the tile latches the hand open.
  3. The content: today's receipts (S3) as `YReceiptRow`s, oldest first; Take back calls `take_back`;
     "Waiting on you: n" with the diamond when a card waits; one line naming each open window that is not
     ours (`toplevel_watch`); then `left_today`, which does not scroll.
  4. The latch ends on Esc, on the Y pressed again, or when the hand's window loses the keyboard.
  5. Two sentences in `one_line.rs`: "Nothing yet. Hold Y any time to see what I have done." and, when
     nothing needs you, "I did N things today. Hold Y to see them."
  6. `describe shell` publishes the hand (open, latched, rows).
- **Unknowns to settle first.** Whether this labwc build places by the pointer (`rc.xml` uses
  `policy="center"` today). If not, the hand stands centred above the dock, as the capture bar does.
  Whether a window that maps under a held pointer leaves the release with the dock: Wayland's implicit
  grab says it does; try it.
- **Check on the VM.** Hold the Y for a second (a virtual pointer through `ydotool` as root, or by hand):
  the screenshot shows the hand and the dimmed windows. Release: gone. Hold, slide up, release: it stays.
  Press Take back on a calendar receipt: `events_between` no longer lists the event, and the row says
  taken back. Esc closes it. A quick click still opens the companion. With Chromium open, the hand names
  it and Chromium is not dimmed. The hand is not in Alt+Tab or the dock. Idle CPU is no higher.
- **Built or to build.** To build. The window-of-its-own pattern and the tile's pointer events are built.

### S17. Y's work in three apps (new; one PR an app)
- **Notes.** The `.meta` sidecar gains `author` and `written` when the write's origin is
  `Origin::Surface { agent: true }` (`apps/notes/src/note.rs`, `intents/writing.rs`). A list row of such a
  note is a `YInk` row and says "Y wrote this"; the rail shows what Y holds about the open note, quoting
  the line. Rows dim by row. Titles wrap. Refresh goes (the framework already watches the files,
  `watch.rs`).
- **Email.** An author on the draft (`apps/email/src/state/draft.rs`). **Check first on the VM:** `compose`
  fills the one composer (`update/compose.rs` l.57); if a helper's draft takes the place of a message the
  person was writing, that is a bug to fix before anything else here. Y's draft gets its own slot.
  `discard_draft` is its take-back. A sent mail that began as Y's draft keeps its edge and says who
  allowed the send.
- **Calendar.** An event whose `creator` is a helper wears the edge in the month, the week and the day.
  The prepared line under an event comes from its prepared folder.
- **Check on the VM, per app.** Make one thing by hand and one through an agent token. At rest only the
  second has an edge. With the reveal on, only today's is lit; an older one of Y's dims with its edge.
- **Built or to build.** Calendar's `creator` is built. The rest is to build.

### S18. The desk (new)
- **Do.** Under the sentence, at most three "next" rows: yours, in white, never the thing the sentence is
  about, with a small "Tomorrow" label when they are not today's. A row has a gold line only when a
  prepared folder exists for it. Ten minutes before a meeting the brief stands there instead (today it is
  a stack at the bottom right, `desktop.slint` l.612). The bar's centre clock hides while the desk's own
  clock is in view. The network mark says "Offline" in a word. The ask field stays as shipped until call 2.
- **Files.** `components/desk_next.slint` (new), `components/desktop_home.slint` (250),
  `components/one_true_line.slint` (150), `desktop.slint` (703, only loses lines),
  `components/status_bar.slint`, `components/bar/network_indicator.slint`, `wire/today.rs`.
- **Check on the VM.** Three events give three rows, none of them the sentence's subject. With a bright
  picture as wallpaper, the text's contrast sampled from the screenshot is 4.5:1 or better. With no
  calendar: no rows and no empty box.
- **Built or to build.** The events and the brief are built. Their place on the desk is to build.

### S19. The scene (new; after S3, S4, S5, S16, S17)
- **Do.** (a) The draft step: a promise (S4) to a matched person (S5), due before an event today, and a
  file the prepare job read that holds the thing. Prepare keeps the passages it read as numbered quotes,
  so an edge can show its words. The reply goes into Email through `compose`, with a receipt. (b) The
  sentences in `one_line.rs`: "You owe <person> the <thing>.", "The reply to <person> is drafted.",
  "<person> has the <thing>." (c) "Read it" raises the companion's `send_mail` card (`outward.rs`). The
  card as drawn: Y's words with their edge, "Leaves this machine" on one line, "Take back", "Asked by",
  the expiry in words with a short Ember segment, and the refusal as an equal button. `ApprovalCard`
  moves out of `components/intent_lens.slint` (2,548 lines) into the kit as it is touched. (d) On the
  send: the promise is kept, and the receipt says sent.
- **Check before filming.** On the VM with the network off and a model on the machine: type the line; the
  promise, the draft and the calendar event appear, and the egress ledger shows no connection. Network
  on; "Read it"; the card; "Send once"; the receipt; hold the Y; take the calendar event back.
  Also confirm that a helper's `compose` and `add_event` raise no card under the rules of #1313 (call 1).
- **Built or to build.** The send card and its gate are built. The rest is to build.

### S20. One ground (was S2, part 2; a PR of its own)
In `theme.slint` (864 lines, does not grow) set `dock-bar`, `bar-bg`, `dock-popover`, `chat-panel`,
`chat-bar`, `osd-bg` to the navy levels. Values only. `config/labwc/themerc` if it repeats the colour.
**Check:** before and after screenshots of Alt+Tab, the dock, the bar, chat and the volume pill on the PR;
with Notes open, the bar, the dock and the header sample to one navy family. **To build.**

### S21. The reference, kept alive (was S2, parts 4 and 5)
`design/living/README.md` (new): the three rules, the inks, the motion table, the seven checks, a
changelog; `concept.html` beside it. The `tests/ui-preview` crate is compiled in CI, so a scene cannot
stop compiling unseen. The lint rule `motion` (an `animate` names a `Theme.dur-` token; a `Timer` in a
`.slint` under `ui/` is a finding unless listed) lands here, alone, with its baseline. **Check:** CI fails
on a scene that does not compile. **To build.**

### S22. The day sky (a proposal, not decided)
First proposed on 3 Dec (#1504); it waits for Pranab's yes. Nothing in this plan depends on it, and the
concept no longer draws it.

## Order, and what can run together

- **First five, in order:** S1 (running), S2, S3, S4, S5. They are data and truth.
- **Two lanes after S3.** The signature: S6, S7, S16, S17. The knowing: S4, S5, then S19. They share no
  files until S19. Hold Y is worth filming as soon as S16 lands, over what the helpers already do, before
  the scene exists.
- **Beside them, any time after S6:** S8 to S15, S18, S20, S21, one screen a PR.

## Hold Y in Slint: the three questions

1. **How the shell tells our windows to enter the reveal.** There is a broadcast today, and it is too
   slow: the theme reaches open apps through `frameworks/yantrik-app/src/watch.rs`, which polls the
   shell's `settings.yaml` every 2 s and backs off to 10 s. What it ends in is the right place:
   `Window::apply_theme` (`window.rs`) sets a Slint global in every window of the app
   (`cx/windows.rs` l.108). So the reveal ends in the same place by a faster road: the control socket
   every app already answers (`control.rs` l.662) and the shell already calls (`app_glance.rs`). One new
   framework method, `app.reveal`, one new kit global, `Reveal`. No app writes code for the default.
2. **How an app knows what Y wrote.** Three records exist: Calendar's `creator` on each event; the
   shell's log of unasked actions (`AuditEntry`: time, helper as claimed and as verified, app, action,
   arguments); the approvals record for asked ones. Notes' save checks (`store/save.rs`, `theirs.rs`) know
   that *another program* wrote a file, not who, so they do not help. What is missing is the object each
   action made, and one record joining the three: S3. Then the shell sends each app its own object ids
   with the reveal (S7), and each app keeps authorship for the edge at rest (S17).
3. **Windows that are not ours.** The shell is one ordinary fullscreen window (`windows.rs` l.497) behind
   the app windows, and it cannot draw on another program's window. In v1 a foreign window is not dimmed
   and nothing is drawn on it. It is the brightest window on screen while the Y is held, and the hand says
   why in one line: "Chromium is not dimmed. It is not a Yantrik app, so nothing in it can be marked."
   If a helper opened it, that is a receipt in the list. Frame "Not ours" shows exactly this. Dimming it
   would need the compositor, and is left for later.

## Calls that are Pranab's

**Decided 7 Dec 2026** (Pranab: "Yes" to calls 1, 2 and the rename in 5):
- **Make, never change.** Y may *make* a new thing without a card: a draft, a new calendar event, a new
  note. Each one has a receipt and a working Take back (S3, #1545). Every *change* to an existing item,
  every send and every delete still needs a pressed card. This narrows #1313 for creation only, and takes
  effect only once S3's app-minted take-back keys have landed. Until then, making still asks.
- **The ask field stays on the desk,** as shipped.
- **Packages is renamed "Software".** Taking Arcade, Studio and Personality out of the launcher is still
  open.

The calls as they were put:

1. **Draft and add without a card.** The scene has Y draft a reply and add a calendar event without
   asking, because both stay on the machine and can be taken back. His 18 Nov decision (#1313) is that the
   companion's changes need a pressed card. By the code the four always-asked questions are deleting,
   sending a chat message, planning work and changing an existing item (`control_questions.rs`); making a
   draft or a new event is not among them. Is "make, never change" the rule he wants?
2. **The ask field on the desk.** As shipped, or a key hint in the button row. The concept shows both
   (the "Ask field" switch); the default is as shipped.
3. **A key for Hold Y.** Super+Y is taken: it asks Y about the window in front (`rc.xml` l.328). v1 is
   the pointer. If he wants a key: tap asks and hold shows, which needs the compositor patch to time the
   key, or another key.
4. **The machine the scene is filmed on.** The Offline chip is only true with a model on the machine
   that can read the note and write the reply.
5. **"Software" for Packages;** Arcade, Studio and Personality out of the launcher for now.
6. **The day sky.** Still a proposal.

## Honest limits

- Ink marks blocks: a row, a card, a pane. A range inside your own text is not marked; the line is
  quoted beside it.
- An app that has not had its rows opted in dims whole. Its header still gives the true count from the
  receipts, and the hand lists every line, so nothing Y did is hidden; it is just not lit in place yet.
- The reveal shows today. An older thing of Y's keeps its edge and dims.
- A foreign window is never dimmed and never marked.
- "Left this machine" is as true as its two sources: the send cards, and where the helpers' account
  connected. The proxy sees where, never what.
- The hold needs a pointer in v1.
- I did not run the OS. Every "built" above is from reading the code at `e215570f`; every check on the VM
  is still to do.
