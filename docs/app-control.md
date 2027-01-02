# The app control surface — a guide

Every Yantrik app publishes what it is holding, and what it can be asked to do, over the same
JSON-RPC socket bus the services use. This page is the guide: why, how to add a surface, and the
judgement calls. **The protocol itself — framing, names, envelopes, the revision, every refusal
and error code, word for word — is [surface-protocol.md](surface-protocol.md)**, version 1, with
JSON Schemas in [schema/](schema/) and the permission rule generated from the code into
[surface-vectors.json](../deploy/yantrik-os/surface-vectors.json). Where this page and that one
differ, that one is right.

Two methods:

```
app.describe {}
  → { protocol, app, summary, state, revision,
      actions: [{ name, description, permission, settles, parameters }] }

app.act { action, args?, expect_revision?, grant?, agent_token? }
  → { app, action_id, accepted, settled, result, revision, summary, state }
```

`accepted` is always true and never means done; `settled: false` means the work was started and
has not finished. `revision` is a fingerprint of the summary and the state; `expect_revision` makes
an act refuse (`STALE:`) if the app has moved on since the caller looked. `grant` carries a
person's Allow; `agent_token` says which of the person's agents a call is for. The spec has the
detail of each.

## Three ways to see, in order

1. **`app.describe`** — our own apps, which publish their state because we wrote them.
2. **AT-SPI** — everyone else's. GTK, Qt, Chromium and Firefox publish their whole widget tree over
   D-Bus for screen readers, and have for twenty years. `a11y-service` reads it; the companion sees
   `list_readable_windows`, `describe_window` and `window_action`.
3. **`analyze_screen`** — a screenshot and a vision model, for what neither can see: a game, a
   video, a remote desktop, an application with no accessibility bridge.

The rule was first written as *semantic for ours, visual for theirs*. That was too pessimistic:
most of theirs is semantic too, and vision belongs third rather than second. A zenity dialog reads
as eleven elements in **1.4 KB** with no GPU — and its Cancel button can be pressed by name,
through the same interface a screen reader uses, with no synthetic pointer.

## Why, rather than a screenshot

The companion can already see the desktop: `grim` takes a picture, the PNG is base64'd and posted
to a vision model, and the model reports what the pixels look like. That is the wrong answer for
our own windows. Notes knows exactly which note is open. Asking a vision model to *infer* that
from a photograph of a window we wrote is slow, lossy, expensive, and needs a GPU that a VPS does
not have. So an app says it instead: a few hundred bytes of exact truth, always current.

**Read it if it will tell you; photograph it only if it will not.** `act` is the same surface
turned around: an app already exposes its capabilities to its own buttons, and publishing them by
name means driving our own software never needs a synthetic mouse either.

## What a caller sees

```
$ yos describe calendar
Calendar — September 2026, 3 events on the 23rd
revision: <16 hex digits>
{ … the state, one key per line … }
  act: delete_event(id?, title?, date?)  [sensitive, settles on return]
       Take an event off the calendar. It is not recoverable
  …
```

(Illustrative; `yos describe <name>` on a running desktop prints the real one.) Minds reach the same
surface through the MCP bridge (`os_apps`, `os_describe`, `os_act`) and the built-in companion's
`list_apps`, `describe_app` and `app_action`.

### What reading an app taints (the MCP bridge, #1062)

`yos-mcp` keeps a conversation from carrying what it read out of the machine: once it has read
something private, it will not type into a page, every command and hand-off asks the person, and
an address it has not been to asks too. Most turns begin by describing an app to learn its
actions, so what counts as a private read is as narrow as the data and no narrower:

- **`os_apps` is not a private read.** Besides the open apps and services it lists every app on the
  machine, running or not, as one JSON object per line: `name`, `for` (what it is for), `opens` (how
  it opens) and `describe_as` (the name to describe it by), from the same list as `describe shell` >
  `state.apps`. Only those four keys, as text, cut at 300 characters; nothing of any app's state.
  The "Open now" lines name the running apps and nothing more: an app's one-line summary is its
  state (a page's title and host, a note's title), so `os_apps` leaves it out and a mind that wants
  it uses `os_describe`, which taints. A person's own `yos ls` still shows the summaries.
- **A describe whose answer holds no state is not a private read.** `os_describe {app, actions:
  "<prefix>"}` runs `yos describe --no-state`, which prints the action signatures behind a sentinel
  line (`(action signatures only: this answer holds no state)`) and nothing else: no summary, no
  `revision`, no state, not even as JSON. The bridge judges the *answer*, not the request: the
  sentinel first and every other line indented, which a summary, a `revision:` line and a state
  object (`{` in column zero) never are. A `yos` that does not know the flag prints the state, fails
  the check, and taints.
- **A describe of an app on the bridge's `NO_PERSON_DATA` list is not a private read.** The list is
  explicit, and **empty today**: `mind-desk`'s describe holds none of the person's data, but any app
  can declare the surface id `mind-desk` in its `.desktop` file and nothing reserves the name, so an
  exemption by name would free that app's state. Every app taints, **including one nobody has
  classified**:
  Calendar, Notes, Email, Files, Weather (it holds the person's city), the shell, the terminals, and
  the browser (its describe holds the page's title, host and tabs).
- **Reading back an app a mind just changed is a read of its real state**, so it is private if the
  app is.
- **An act that went through marks the conversation, unless its action is on the bridge's `LEAVES_NO_MARK` (#2056).** The mark is
  `<app>.<action>`, set after a call that answered (one that failed saw nothing), for every action of every app and for every
  browser tool, `web_read` and `web_text` among them: an app answers with its own text, and a read that left nothing let the next
  command, hand-off or address go by a session's Allow. The rule names what is safe and never what is private, so an action
  added later, or one nobody has read the answer of, marks. The list holds the few that do not, each with its reason in the
  source: what the mind itself gave or set (`notes.new_note`, the volume and the other settings, opening or moving a window,
  making or renaming a file or folder it named), the approval machinery's own answers, and `shell.files_list` and
  `shell.files_find` (names only; `files_look` marks). Their answers say that the act was done and nothing else the app says:
  the `state:` and `(more state: ...)` lines and the summary line are dropped (`answer_of`), because an app's state and its
  summary can hold the titles and words of other things (a song, a folder, a running command). A field of the result that holds
  such words goes too (`ANSWER_LEAVES_OUT`: `app.state` of `open_app`, the file of `music.pause`, a notice). The acts that name
  a window (`close_window`, `focus_window`, `minimise_window`, `maximise_window`, `show_desktop`) are not on the list: their
  answers hold window titles.
- **A refusal that comes from an app marks as an act that went through does**, since the app's own no can carry its words (the
  calendar's "nothing called X on that day; the day holds: ..."). A refusal of the desktop (a card said no, a mode, a grade, a
  grant) or of the bridge, and the surface's check before any handler, marks nothing. `GRANT:` and `REACH:` count only at the
  start of the refusal, after `yos: ` and `<app>.app.act refused: `, and `no socket for` only in an error that is not an app's
  refusal: an event titled "REACH: 5k run" is still the calendar's.
- **A page read marks (`browser.*`), and does not refuse typing and clicking in a page.** The mark counts for commands,
  hand-offs, addresses, sends and a calendar correction; the card for typing or clicking in a page stays, with one more line,
  "A page was read in this conversation." Any other private mark still refuses them. `yos-mcp-selftest-marks.py` holds every entry to an action some app's source declares, and every other
  action of those tables to the mark. Which mark follows what is unchanged: the screen reads, `files_look`, a command's output,
  another agent's session and a hand-off that waited keep the marks they had. Hermes, Pi, DeepSeek, OpenClaw and Mind reach the
  desktop only through this bridge; `yos` run in a mind's own terminal is a command, whose output marks.
- **A tainted `web_go` is an access decision, not a dead end.** It raises the person's card, showing
  the exact, whole address (the shell draws it whole or does not ask), asked whatever the mode, with
  no "allow for this session". The address on the card is the form the browser will send, made by
  `wire_address` in `yos-mcp` (the one shared function for any card that shows an address; word it
  with `shown_url`): the host in punycode, every non-ASCII, control or whitespace character
  percent-encoded, so nothing on the card is invisible and a look-alike host shows as `xn--…`. A
  host with no valid name is not put to the person at all. Allow opens that address once: the grant is bound to its exact
  arguments and spent by the browser's own dispatch. No answer, or no, opens nothing. Typing into a
  page (`web_type`) stays refused, and an address the session has already been to, with nothing in
  its query, fragment or userinfo, still opens unasked.

The signatures-only answer trusts an app's action declarations (names, parameter text, enum values)
to be static, as every first-party app's are; a third-party app that wrote state into them would not
be caught.

- **To look without tainting, pass `actions`** with the family word (`agent_`, `files_`): the prefix of
  an action's name up to its first underscore, not an exact action name. An exact name is answered
  with the family word to use instead.
- **A tainted hand-off, command, fetched address or send raises the card in every mode, full bypass
  included**, for a mind that reaches the desktop through the bridge. It is one of the named exceptions to
  `bypass_all` asking nothing (the others, `always_asked`: `allow_location_lookup`, `allow_background_research`, `report_problem`, and the companion's questions `delete_for_good`, `send_chat_message`, `plan_work`, `change_item`, `outward_act`), and the card is never skipped. **Not covered:** the built-in
  companion's own mail send (`companion-tools/outward.rs`, gated by `gate::decide` alone), which
  carries no taint, so in `bypass_all` it sends without a card; the mode panel says so. the bridge sends `tainted: true` on `request_approval` and the shell
  (`taint_ask::resolve`) turns any `Run` into an `Ask`, whatever a session or standing rule says.
  The shell honours the flag only for those classes (`taint_ask::is_sink`), and ORs in its own taint
  record for a caller it follows (a believed `<harness>:main` token); a tokenless bridge or a
  sub-agent is one it cannot place, so those get the card only from the bridge's flag. Plan
  mode and the machine's ceiling still refuse first. If approvals are off for a test run
  (`set_approvals_off_for_test`), or no card can be shown, the call is refused with that reason; it
  is never run unasked. The grant the card mints is the store's: bound to the exact app, action and
  arguments, spent once. An older shell that does not know `tainted` and answers `not_needed` is a
  refusal at the bridge, not a go-ahead. Everything not tainted is decided as before, in every mode.
- **A sink is declared on the action, not named in the bridge.** An action says in its published
  purpose `.leaves_machine()` ("What it is given may leave this machine.") or
  `.fetches_address("url")` ("It fetches the address in `url`."), as `.open_ended()` says it runs
  what it is given. From a tainted conversation the first asks every time; the second is
  visited-or-ask like the browser's `go`, with the address shown whole in its one ASCII form. An
  action that takes an address parameter (`url`, `uri`, `link`, `href`, `webhook`, `endpoint`,
  `address`) must declare `fetches_address` for that parameter: in a Rust app, `Action::schema`
  panics in a debug build (every test) otherwise. That check is Rust and debug only, so the bridge
  also treats an address-named parameter as a fetch at call time, from a tainted conversation, when
  the action declares none (the Python SDK has no builder). Every check on a call's arguments reads
  the one dict that is sent (`sent_args`); a declared fetch whose address is missing is refused. Free text that leaves the machine cannot be found by a
  parameter name, so `leaves_machine` is a declaration an author makes; the sweep of every app's
  actions is in #1080. Declared today: `download-manager.add`, `shell.report_problem`,
  `studio.generate`; hand-offs and commands keep their lists.
- **`YOS_MCP_NO_TAINT=1` turns the taint off only on a machine that declares it holds no person's
  data**: `/etc/yantrik/no-person-data`, a regular file owned by root and not group- or
  world-writable, in a root-owned directory the same (checked without following symlinks). The
  variable alone does nothing, so a mind that sets it on a person's machine gains nothing, and it is
  never a setting. A missing or too-open marker leaves the taint on (fail safe). A process in a user
  namespace (its uid map is not the identity) is refused, since it can mount a `/etc` of its own; a
  process that overmounts `/proc/self/uid_map` as well cannot be told apart in-process, and what
  protects the machine is that the bridge a harness launches runs outside any mind's namespace. The live
  instance's installer (`deploy/live/director/setup-director.sh`) writes it.

**One answer per conversation (#1521): retired (#1687).** It was only ever offered on a card raised in the old
plain Bypass, which is Auto now, and Bypass raises no card, so nothing offers it. The scope is still a
conversation, named by the shell (`conversation_allow.rs`), and the taint still follows it in Ask and Auto.

**Known limit (accepted by the owner, 5 Dec 2026, #1521).** While in plain Bypass, other work on the same
Hermes gateway (a background job, a scheduled task, another chat surface) shares the Lens conversation's
answer, given in any earlier turn, until **+** or Bypass ends; every command is audited. A turn is the
Lens's by the host's in-flight assignment, not by what the Agents store shows. The conversation button
is the answer only: no session rule, so no other mind, and nothing outlasts Bypass. A follow-up will give
each Hermes session its own identity.

Only the person's **+** in the Lens clears a scope, marks only add, an unreadable record is tainted, and no
tool lets a mind clear its own taint. None of this is in the decision table (`mind_mode::decide`,
`mind-mode-vectors.json`): it is the bridge's.

## Adding a surface to an app

```rust
use yantrik_app_runtime::control::{Action, App, Param, View};

App::new("notes")
    .describe({
        let ui = app.as_weak();
        move || {
            let Some(ui) = ui.upgrade() else { return View::new("Notes — closing") };
            View::new(format!("Notes — “{}”, {} words", ui.get_current_title(), ui.get_meta_word_count()))
                .with("open_note", ui.get_current_title().to_string())
                .with("unsaved", ui.get_is_modified())
        }
    })
    .action(
        Action::new("open_note", "Open a note by title").arg(Param::text("title")),
        move |args| { /* … */ Ok(serde_json::json!({ "opened": true })) },
    )
    .serve();
```

Call `serve()` from the thread that owns the window, **after** the app's initial load — a first
`describe` should not catch a half-built window — and before `run()`. The runtime publishes
`protocol: 1`, computes the revision, and runs every check in the spec's order before your handler
sees a call. Then run `yos check notes` (below) and fix what it says.

**A surface with no window** — a service, an adapter for somebody else's program, a tool — uses the
same dispatch without Slint: `yantrik_surface::Surface` (re-exported by `yantrik-service-sdk`).
`Surface::new(id).describe(…).action(…).serve()` binds `app-<id>.sock`; a service that already
serves methods of its own keeps its `ServiceHandler` and hands `app.describe` / `app.act` to
`Surface::answer`. `examples/hello-surface` is the smallest complete one, and [`docs/sdk/`](sdk/README.md)
the guide for writing one.
Like any app, it is found while closed by the keys in its `.desktop` file (below).

**Parameters are typed, and the type is checked.** `Param::text`, `number`, `integer`, `flag`,
`one_of` (an enum), `array` (of a type) and `object`, each optionally `.default(…)`; `describe`
publishes them as JSON Schema, and your handler always reads the declared type: what a caller
sends that converts without loss is converted (`"12"` for an integer, `67` for text), and anything
else is refused before your handler runs (spec §4, §5 step 7). Declare what the handler reads: an
id read with `as_i64` is an `integer`, not a `number`. `Action::expected_seconds(n)` tells a caller how long to wait.

### Rules that are not optional

**Every action calls the callback the button calls.** `ui.invoke_open_note(…)`, not a
reimplementation. One code path, so an action cannot drift away from what the app actually does.

Watch for two-way bindings. A Slint toggle usually flips its own `in-out` property and *then*
calls the callback, so `invoke_toggle_units()` alone is a no-op — the action has to do both halves
in the same order the switch does. Read the `.slint` before assuming `invoke_x()` is the whole
gesture.

**The summary is one line a person could read.** A caller surveying every open window pays one
line per app, not sixteen state objects. Put the thing worth knowing first: a failed service leads
the shell's summary ahead of the window count, because trouble is the reason to look.

**The state is a glance, not a transcript.** Titles, not bodies. Ten processes, not four hundred.
The largest thing a surface carries — a log tail, a document body — goes in only when the caller
is plainly looking at it, or every describe pays for it. Keep very small and very large floats out
of it: they are where ports compute the revision differently (spec §6).

**Say what is true, including when it is nothing.** An app whose data is a stub should not publish
a surface over it. A vision model guessing at a screenshot is bad; a confident lie in JSON is
worse.

**No secret travels in `args`.** `args` is what the approval card draws and the audit log keeps. A
passphrase, a PIN or a password among them is shown to whoever reads either; `yos check` fails a
parameter named like one.

**A file an agent names is held to the rule for agents' files.** An app runs as the person, so
`open` for an agent reads anything the person can read, and `describe` reads it back. An agent
names only a file in the person's home, outside its protected places (keys, credentials, Yantrik's
own data and state, the files that run as the person), and writes nowhere hidden where programs
read their startup: `yantrik_ipc_contracts::home_paths` (`may_read_file`, `may_write_file`), or in
Python `yantrik_surface.files`, which asks the shell for the same rule. A document the person
opened from anywhere else is not read back to an agent, nor changed or copied out for one. The
person is not asked. Every action that takes a path is listed in `tools/xtask/agent-files.txt`
with the file that applies the rule, or why it needs none; `cargo run -q -p xtask --
check-agent-files` (and `cargo test -p xtask`) fails an action that is not.

### Grades, and who is asked

Every action declares its grade — `safe`, `standard`, `sensitive`, `dangerous` — and the default is
`standard`:

```rust
Action::new("kill_process", "End a running process by pid").risk("dangerous")
```

Apps do not have one risk level: reading which note is open and killing a process arrive through
the same door. Grade within an app rather than across it. Starting a container is recoverable and
stays `standard`; stopping one interrupts what it was serving and is `sensitive`; removing one
takes its writable layer with it and is `dangerous`.

**The description counts too.** Say in it when an action cannot be taken back — "It is not
recoverable", "cannot be undone", "permanently" (the spec lists the seven phrases). The dispatch
reads it: in every mode but Bypass (`bypass_all`), which asks nothing, such an action is asked about whatever its grade above `safe`,
and no session rule covers it. Calendar's `delete_event` is `sensitive` and says so; before this
rule reached the dispatch, `yos act` ran it in auto with nobody asked while the MCP bridge and the
shell would have asked.

**A mind may correct what it made in this chat (#2031).** In Ask me first every change asks, with one
exception: an action on the short list `make_list::CORRECTIONS` (today `calendar.update_own_event`)
runs without a card when **all** of this holds, and anything unknown is a card as before.

1. Its app publishes the take-back for it (`take_backs` in `describe`: `take_back_correction`).
2. The thing was made by this very agent in this chat: the app's own record (`own_record.rs`, the
   creator the store kept and the maker the app kept), against the agent the shell verified, **and**
   the chat is the same. The person's chat with a mind is always `<mind>:main`, and + does not change
   that id: it begins a new taint scope. So when the app tells the shell it made something
   (`record_made`), the shell keeps the taint scope of the maker's chat beside the thing's id
   (`own_chats.json`, over a restart too), and a correction asks for the same scope now
   (`make_list::own_for`). No scope known, then or now (a sub-agent, a gateway, a program), is a card.
3. Nobody has changed it since: the app keeps a stamp of the event as the agent last left it, and
   a change by the person, a sync or another program moves it.
4. It happens in a turn the person opened and that is still open (`turn_now::persons_turn_open_for`).
5. The conversation has read nothing private outside Calendar, and the call is not marked tainted.
   What Calendar's own actions leave (`make_list::OWN_APP`, mirrored by the bridge) does not count
   for this condition: a mind that adds an event and looks at the day to check itself does not spoil
   "sorry, 16:30". A correction lets nothing leave the machine (6), so a private read is no danger by
   itself; every other mark counts because it is the only trace there is of text from outside (a
   mail, a screen, a command's output) that could steer it. The marks stay in the scope for
   everything else the taint rule decides. Text from outside has a list of its own in the scope
   (`taint_scope::Scope::outside`, #2049), never `read`, so that a public page does not make commands
   ask: a correction asks as soon as it is not empty (`make_list::correction_is_steered`). Only the
   shell's `web_search` and `web_fetch` write there so far; the bridge's own reads of outside text
   (a mail, a screen, a page in the browser, a command's output, another agent's answer) go on
   marking `read`, and get `outside` in web 3. Until then nothing that asks today stops asking.
6. It stays inside the thing: no remote copy, nobody on it, not a series.

The app publishes how each event it holds for an agent stands in its `state` (`own_events`: `id`,
`maker`, `untouched`, `inside`), from the events it already holds and without a call to the service;
what it does not hold is left out, and so is an event that was corrected ten times, and that is a
card. The shell weighs it against the agent it
verified (`make_list::own_for`) and `Modes::decide` applies `make_list::corrects_unasked`. The bridge
does not decide this one: with a correction it asks the shell, as it does for a run that rests on a
session rule, tells it when the conversation has read anything besides those marks, and runs it only
on the shell's `not_needed`. Both deciders are held to `deploy/yantrik-os/own-vectors.json`.

When the app's own facts say no (the event was changed since, it is older than this version's
record, another agent or another chat made it, it reaches outside the calendar), the shell does not
raise a card whose Allow the app would refuse: it refuses at once, in a sentence that names
`update_event` with the same arguments (`make_list::refused_before_card`), which asks as it always
did, and the bridge hands that sentence to the mind as it is (it begins `OWN: `, as `REACH:` does).
In Auto and Bypass, where `update_event` runs without a card, the sentence says so; so the
correction is refused there as well, which is a change from before. What the shell cannot tell
(an event the app did not publish, a scope it cannot read) and what it alone holds (the turn, the
taint) stay a card. Every delete, every send, `update_event`, plan mode and the machine's limit stay
as they were.

The app checks 2, 3 and 6 again when it runs the action, against the store, under one lock held
from its first read to its stamp: it reads the event, checks the stamp, reads it again, writes, and
compares what the store holds with the event as it was checked plus the write that was sent (all of
its fields, not only the ones asked for) before the event gets its new stamp. Every other write of the
app (`update_event`, a make, a delete, a take-back) takes the same lock. A change of the person's that lands in between is theirs: the correction is refused,
or the event is left unstamped (which is "touched") and no receipt is kept. The same holds for two
corrections at once and for Take back. The service has no compare-and-set, so a change that lands
between the second read and the write itself is found only by the comparison afterwards.

Each correction answers with an `object` of kind `correction` and a `take_back` (`take_back_correction`,
`shell_only`), so it has a receipt of its own ("Moved from 15:00 to 16:30 — “Dentist”") with Take back.
The sentence quotes what stood there (shortened, its own quote marks made plain) and ends with the
title, so that no title can tell another story. Taking it back puts back what that correction
changed, and the record keeps no more than that, only while the event is
still exactly as that correction left it; otherwise it says why not. Two corrections in a row are
undone latest first. The take-back of the make (`take_back_event`) stays as it is. The chat a make was made in is
recorded only while a turn the person opened is still open for its maker, and what the bridge answers
a mind for a make or a correction is the action's own result, without the app's state line.

The check is the app's own dispatch, the same on every door — the MCP bridge, `yos act`, the
companion, and a raw JSON-RPC client on the socket all meet it. Above the machine's ceiling
(`tool_permission` in `settings.yaml`) nothing runs:

```
CEILING: system-monitor.kill_process is graded `dangerous`, above this machine's `sensitive`
ceiling (`tool_permission` in ~/.config/yantrik/settings.yaml), so it was not run. An action at
that grade needs a person to authorise it directly — raise the ceiling in Settings if that is the
intent.
```

Under it, the person's mode decides what runs unasked, and anything past that needs a **grant** —
the `request_id` the shell's `request_approval` minted and a person's Allow turned into one:

```
GRANT: calendar.delete_event is graded `sensitive` and its own description says it cannot be
undone, and this machine is in auto mode, which asks before anything that cannot be undone — so it
was not run. Ask the shell for approval first (`request_approval` with this app, action and these
exact arguments, poll `approval_status`, then send the granted request_id as `grant` on app.act —
`yos act` does all of that for you), or have the person at the machine press Allow when the card
appears.
```

`yos act`, the MCP bridge and the companion's `app_action` put the card up, wait for the person,
and act again with the grant. The dispatch spends a grant through the shell only once the ceiling
has passed — an Allow is never used up on an act the ceiling refuses — and only after checking
that the process answering as the shell is the shell. `describe` needs nothing.

The companion also holds itself to its own cap, `tools.max_permission`, before it sends anything:
`Permission denied: 'system-monitor.kill_process' is declared dangerous but max is standard`. That
is the companion's courtesy on the same ladder, not the boundary; the dispatch's is.

In `plan` mode the shell raises no card, so nothing above `standard` runs on any door. Plan's
refusal of `standard` itself stays the MCP bridge's and the shell's: the desktop's own processes
make `standard` calls on these sockets (an app starting its service through the shell's
`start_service`, a second launch handing its file to the open window), and the dispatch cannot
tell them from a mind until callers carry an identity (#43). That is the one place the doors
differ, and the vectors name it.

A mind running as one of the person's agents also carries an **agent token** beside `args`, the
same way: `{action, args, grant?, agent_token?}`. It says which agent the call is for, and it is
never an argument. The dispatch hands it to the handler as `control::agent_token()`, and removes any
`agent_token` a caller put inside `args`. `yos act` sends it from `--agent-token` or
`YANTRIK_AGENT_TOKEN`. The shell's `agent_run` / `agent_job` / `agent_input` / `agent_kill` resolve
it against the kernel's account of the caller (see `design/agents-workspace-2026-09-23.md`,
decision 3). The MCP bridge started with `YANTRIK_AGENT_TOKEN` passes it to `yos` through the
environment — never on the command line — and offers the agent's terminal as `run_command`,
`command_status`, `command_input` and `command_kill`. See [harness.md](harness.md).

The same token decides which agent's pane an approval card is drawn in (`request_approval` puts
it on `Verified.agent`, and the card names it), and who is asking for `new_agent` (sensitive),
`send_to_agent` and `stop_agent` (standard), and `read_agent` and `show_agent` (safe) —
`control_agents.rs`. A call with no token is the person's; one whose token is not believed is
refused. `consume_approval` binds a spend to the asking agent (#182): a caller that carries a
token spends only the grants asked for it, whichever door the spend comes through. A Rust app
forwarding a spend sends the pid the kernel stamped on the call its token arrived in as
`caller_pid`, because the peer of the forwarded call is the app itself — and the shell honours
that pid only when the forwarding process's executable, as `/proc` names it, is called like one
of the desktop's own binaries (`yantrik-*` or `*-service`); a direct caller is judged by its own
kernel pid, never by one it wrote. The check is a file name: it keeps one agent from spending
another's grant, but code running as the person's own user can copy or exec a binary with such
a name and forward a pid it chose — the same-user limit #154 describes. Python SDK spends
(Blender, LibreOffice) do not forward the token and are unbound, as are spends that carry no
token at all.

The Agents workroom's pages are `show_workroom` (safe), read back under `workroom` in `describe
shell`: the counts and each mind's state for any reader, the desks and the requests waiting for the
person's own — `control_workroom.rs`. The answer says what the screen shows after the call and adds
a `note` when that is not what was asked.

`shell.run_recipe {recipe, inputs?}` starts a recipe — a formation among them, whose Agent steps
hand work to catalog roles through `hand_off` (see [harness.md](harness.md), Formations). It is
**sensitive**: it starts agents. Its run is given the leave for its agents that the companion's own
`run_recipe` tool, graded standard, is never given. `answer_recipe`, `pause_recipe`,
`resume_recipe` and `cancel_recipe` are standard.

An agent started from a role in the agent catalog (`shell.hand_off`) is also held to the role's
**reach** — the surfaces it may touch (`notes`, `shell.agent_run`, `shell.agent_*`) and a grade
ceiling narrower than the machine's. Every door that lifts a token checks it before any grant is
spent and before the handler runs: a window's dispatch here, a service through
`yantrik_service_sdk::reach::permits` before `gate::permit`. The shell publishes each such agent's
reach in `~/.config/yantrik/agent-reach.json`, keyed by the SHA-256 of its token (never the token),
and an act outside it is refused with `REACH:` and a sentence naming the role
(`yantrik_ipc_transport::reach`). One act is decided by its arguments: `shell.open_app` is within
a reach that names the app it opens, whatever the ceiling — a closed app cannot be read, so a
reach that named it and could not open it named an app the role could never use, and opening a
window is not an act on its data. Every act on the data still meets the surfaces and the ceiling
once the app answers. A token with no reach is not held; a call with no token is the person's.

The rule lives in `yantrik_ipc_transport::gate` (re-exported as `yantrik_app_runtime::control`), so
a service that answers `app.act` in its own handler meets it too, without linking Slint. System
Monitor, Notifications and Weather do: each lifts an agent token off the call, then calls
`gate::permit` with the grade **and the description** from the table it publishes in `describe`,
and refuses in the same words. Their dispatch is otherwise their own and not yet the protocol's
(the spec's *Known deviations*); the surface SDK moves them onto the shared one.

**Some things do not belong on the surface at all.** Email publishes `compose` and not `send`: a
draft can be read before it leaves, and mail that has gone cannot be taken back. A second, worse
path to something we already do properly is not a feature either.

The terminal is the worked example of that judgement being revisited. It published no way to run
commands, because the companion's `run_command` already did that on a worker thread. What changed
the answer was noticing what `run_command` cannot do — run something in the window the person is
*looking at*, so they see what the agent ran. That is a different capability, so `run` exists, is
`sensitive`, and shares one `exec_command` with the key handler.

**And some things should not have a surface yet.** The download manager had none while every
button only logged a line, and got one once a real transfer engine was behind it.

### Every action, and the grade it holds

#48 asked the question of two actions in Weather: `add_location` and `set_units` wrote choices
into `~/.config/yantrik/weather.json` that were still standing after a restart, and both were
graded the same as opening a window. The fix is a rule, so the rule was walked across every
published action on every app and service surface: **an action whose effect outlives the turn
that made it — a persistent setting, stored configuration, anything a restart reads back — is at
least `sensitive`; showing, reading and opening stay `standard` or `safe`.** Five actions moved:
Weather's two, and the shell's `pin_app`, `use_harness` and `set_do_not_disturb`, each of which
writes a setting into the shell's own settings file. This table is the record of the walk.

One distinction the table leans on, because it is what kept the walk from regrading every save:
**configuration against content**. A choice about how the app or the machine behaves from now on
— which mind answers, which units readings arrive in, what sits on START — is configuration, and
configuration asks first. A thing the person owns — a note, an event, a document, a scene — is
content, and a content action a paired action takes back stays `standard` (`add_event` beside
`delete_own_event`; [the grade guide](sdk/grades.md) argues the line).

| Surface | Action | Grade | Why |
| --- | --- | --- | --- |
| shell | `read_message`, `open_lens`, `close_lens`, `show_desktop` | safe | reads and showings; nothing written. `close_lens` puts the Lens and its chat panel away as Escape does, keeping the conversation and any draft; `describe shell` › `lens.close_with` names it while the Lens is open |
| shell | `open_app`, `start_service`, `refresh_apps`, `send_message` | standard | launch, start, rescan, say a line to the desktop — undone by closing or stopping, nothing stored |
| shell | `show_where` | safe | With no arguments, list known Settings places. With `words`, return `matched`, `ambiguous`, `no_place_yet` or `no_match`. A missing match does not establish that a setting is absent. With a published `id`, ring only a visible control in the active window for up to eight seconds. No clicks, scrolling or navigation. Only the person’s own question can lead them to the page. While Settings is open, `settings.guide` lists the places and their visibility. Coordinates stay in Settings. After one successful pointer request, another needs fresh input from the person. |
| shell | `show_screen`, `show_app`, `focus_window`, `close_window`, `minimise_window`, `maximise_window` | standard | moving and placing windows; the state they change dies with the session |
| shell | `pin_app` | sensitive | **regraded (#48)**: writes the START pin list into the shell's settings, and it is still pinned after a restart |
| shell | `use_harness` | sensitive | **regraded (#48)**: writes the preferred mind into the shell's settings — a choice about who answers from now on, across restarts |
| shell | `set_do_not_disturb` | sensitive | **regraded (#48)**: writes `dnd_mode` into the shell's settings; left on, it swallows every notification that follows, quietly, until somebody notices |
| shell | `set_volume`, `set_mute`, `set_brightness` | standard | the machine's own output level and backlight, which the keys move too and the same slider takes back; nothing is written to the shell's settings. They answer with the level read back from PipeWire / the panel, and `set_brightness` refuses on a machine with no backlight |
| shell | `set_theme` | sensitive | changes the look of the desktop and every open app, as Settings, Appearance does: one of the eight looks, or the accent, window colour, how solid windows are, icons and whether the wallpaper is kept; saved in the shell's settings, and it rewrites files outside the shell (labwc's themerc, foot's colours, GTK's scheme) on a worker. `describe shell` lists the looks under `theme`; the answer is what the shell reports back. The names before #2192 (lake, first-light, nightfall, bridge) are still understood |
| shell | `set_dark_style` | sensitive | switches between light and dark through the Quick Settings tile's own callback, or to automatic (by the sun), which saves it into the shell's settings: still in force after a restart, the #48 rule `set_theme` and `set_do_not_disturb` are graded by. It writes what `set_theme` writes. `describe shell` › `settings.dark` is the mode in use |
| shell | `desktop_place`, `desktop_archive` | sensitive | the desktop's icons (#1030). `desktop_place` puts one icon in one free cell of its grid and the layout is saved in `~/.yantrik/desktop_layout.json`, so it is still there after a restart. `desktop_archive` moves one thing from the desktop to `~/Archive/<date>/` and **never deletes it**; the person gets an Undo toast. Both name an icon by the name `describe shell` lists under `desktop.items` (never a path, and never one outside the desktop folder), both refuse a desktop a mind may not look into (`control_files_mind`), and both answer with what was done, read back. `describe shell` › `desktop` carries the folder, the grid, `snap`, `icons_shown` and `items` — name, kind, x, y, cell, selected — and nothing from inside a file |
| shell | `report_problem` | sensitive | sends what it carries out of the machine |
| shell | `install_harness`, `start_harness` | sensitive | fetches software onto the machine; decides what it runs on every login |
| shell | `set_mind_panel` | safe | showing: how much of one panel is drawn, remembered in the panel's own file; nothing sent, run or granted |
| shell | `lock` | safe | only takes access away — Super+L must lock, not ask about locking (#215) |
| shell | `start_app` | safe | starts an app of the framework's instance with no window so a describe or an act on it answers; it opens nothing the person sees and takes only an id (#978 step 1) |
| shell | `capture_open`, `capture_region`, `capture_screen_to_clipboard`, `capture_record_toggle` | safe | the person's capture keys (Print, Shift+Print, Super+Shift+S, Ctrl+Print, Super+Shift+R): a key must not raise a card, so each refuses any caller the shell takes for a mind instead (design/capture-2026-10-15.md) |
| shell | `screenshot_mind_view` | safe | a mind photographing its own display; saved to ~/Pictures/Screenshots and the person told which mind took it; one every 2 s from minds, and none with under 1 GB free |
| shell | `screenshot_screen` | sensitive | a picture of the person's desktop; its purpose says it cannot be undone, word for word as `read_screen`'s, so it asks every time and no session rule covers it; the person is told which mind took it |
| shell | `open_capture` | sensitive | opens a saved screenshot or recording in Mind View's viewer or player; each is a picture of the person's desktop, so its purpose says it cannot be undone, word for word as `read_screen`'s, it asks every time and taints as a screen read. `~/Pictures/Screenshots` and `~/Videos/Recordings` are protected places (`home_paths::PROTECTED`): Files, the apps' `open` and the file tools refuse them to every agent, and this is a mind's one way to one |
| shell | `record_start`, `record_stop` | sensitive | recording Mind View only (`target` offers `mind_view` and nothing else): the person's desktop is never recorded for a mind. The red dot shows for every recording; locking stops it. A mind's ends after 30 minutes (`RuntimeMaxSec`) at a fifth of the default CPU weight, and the person starting their own stops it |
| shell | `files_go`, `files_enter`, `files_open`, `files_up`, `files_new_folder`, `files_new_file`, `files_select`, `files_view`, `files_rename`, `files_copy`, `files_cut`, `files_paste`, `files_trash_selected`, `files_undo_trash`, `files_toggle_trash`, `files_refresh`, `files_cancel`, `files_terminal` | standard | driving the Files screen; what they change is content, taken back by the paired verb or recovered from Trash; `files_new_folder` and `files_new_file` answer the disk's own fact, **settled**, from the create call itself (`EEXIST`), not a stat beside it: `{"created": "<absolute path>", "kind": "directory"\; `files_go` answers, **settled**, what the folder holds (`{"path", "exists": true, "entries", "first": [up to 12 names, folders end in `/`], "more"}`), and a missing folder is refused with the `files_new_folder` call that makes it; `files_new_folder` takes a nested path (`a/b`, `~/a/b`), makes the missing parents (each level judged as a single make is, `..` refused) and lists them in `made_parents`; `files_list` (safe) reads a folder with no screen involved, up to 60 names; a Mind's `files_rename` and `files_delete` are **one step**, not a check of a path and then an act on it: the folder is opened with no link on the way (a folder that is, or lies below, a link is refused), the verdict is about where that open folder really is and not the path that named it, and the entry is resolved inside that descriptor, so a folder moved or an entry replaced while it was being checked is refused and left where it is; an entry that is itself a link, in an ordinary visible folder, is renamed or trashed as the link and never what it points to (#1078). `files_open` takes a whole path (#1907) in `path`, or in `name` (`~/site/index.html`, `/home/<user>/site/index.html`), or `parent` with `name`: split by the splitter `files_new_file` uses, then the same checks as ever (the folder, the app the file opens in, the entry with links followed; no `.`/`..`, no hidden name, a file); it never reads or moves the person's screen, and a Mind's answer never says which screen the person is on. **A Mind is not let open any file with `files_open`, by whole path or by name**: it opens a window, and the app rule (`agent_verdict`, #942, #953, #978) refuses a window of every kind to a mind; that rule is unchanged. By whole path the refusal is one sentence that names the act of the mind's own that opens that file, taken from the rule that refuses (`agent_open::refusal_for_path`): the editor's `open path` for text, the image viewer's `open path`, the browser's `go url` for a web page or SVG (the local types its `go` opens, listed once in `agent_open::BROWSER_GO_TYPES` and held to the browser's own list by a test), the same `open path` of yDoc, ySheets and yPresent for their files, or, where no act of its own does (a PDF, which `go` refuses for a local file, sound and video, an office document, any other app), that the person can open it from Files. The folder is judged first, so the sentence says nothing of a folder the mind may not see. So the everyday line is `files_find words`, then `editor`: `open path` for a text file. `files_find {words, path?}` (safe) lists names under a folder (the home by default) that hold all the words in any order, ignoring case, spaces, `-`, `_` and the extension: newest first, at most 20 with whole path and date and `more`, hidden folders not entered, no link followed (each folder is opened without following a link, and the handle that is read is the one judged); bounded to 20000 entries, 3 s and 8 levels, and the answer says which bound stopped it (`stopped_early`, `not_entered`, and `not_read` when something could not be read or judged); names only. The walk is the crate `yantrik-file-find`. For a Mind only folders `files_list` would show it, asked at every level. **How the rule is asked (speed):** the protected places are worked out once per find (`home_paths::Walk`: where each really is, so a moved or linked place counts) and each name is judged against them in memory, matching or not, so a protected name costs what an ordinary name that does not match costs; the full rule (`home_paths::stat`: where the file really is, in the home, outside the protected places, no second name) is asked only of a name that matches, before it is given, and a folder is judged again by its opened handle (in the home, not protected, where it really is); the walk's root gets the full rule as spelled and as its handle is. What a Mind is told is made only of what it may see: `looked_at` counts the entries it may see (not dotfiles, links, protected names or folders it may not list), a folder it may not list sets neither `not_entered` nor `complete`, a protected name is judged before it is matched, and no folder is ever named as refused or unread. `complete` is false, without naming anything, when a folder or file was left out because it could not be read or judged: unreadable or gone, a name that is not text or that begins or ends in a space (the rule would read it as another name), a file with a second name (hard link), a folder swapped for a link or for another place after it was found, or a starting folder that changed after it was first checked. `files_new_file` takes optional `text` (#1877): a NEW text file in one step, up to 256 KiB, same grade; it never replaces a file that is there (`existed`), never follows a link, stays in the home and refuses hidden names and folders, every place that starts by itself, and what something else would act on (`home_paths::left_for_others`, the same for a mind's `files_rename` and `files_new_folder`, the editors' `save_as` and the companion's writes): `node_modules`, a git directory by its shape, and the files other minds read as instructions (`AGENTS.md`, `CLAUDE.md`, `*.mdc` and their like, any case). **A Mind never moves the person's screen (#1033):** its `files_go`, `files_enter`, `files_up` move a private per-caller cursor; `files_new_folder`, `files_new_file`, `files_rename`, `files_delete` take `path` (or `parent` + `name`) and act on it; `files_select`, `files_copy`, `files_cut`, `files_paste`, `files_trash_selected`, `files_undo_trash`, `files_toggle_trash`, `files_cancel`, `files_terminal` are refused for a Mind with a sentence; `open_app` and `show_screen` of a shell screen, the launcher, the ask bar, the workroom, the switcher, the panels and `show_desktop` are refused the same way |
| shell | `files_look` | standard | Reads by `path` like the editor's `open` and marks the conversation as having read private data. A folder returns the newest 40 visible entries scanned with sizes, local dates and up to two lines of text (120 characters per file, 3,000 in total). Links and mounts are listed without visiting them. `counts` gives `hidden`, `more` and `partial` (scan stops after 2,048 entries or two seconds). One file returns up to 40 lines or 12,000 characters. The short `yos` answer trims previews before names to fit the Mind's limit. Use `--full` for all returned fields. Home and protected-path checks apply even to direct calls. No window or tab opens. |
| shell | `files_delete` | dangerous | destroys without a trash |
| shell | `check_update` | safe | reads |
| shell | `prove` | standard | the companion proves itself on request (#1291): the first run's three checks ("Can it answer?", "Can it remember?", "Can it reach the desktop?"), by the same code and in the same order, `yos act shell prove`. Graded as `send_message` is, because it makes the companion take a turn with the person's provider. Run on a worker, one at a time (a second ask is told "already running" and shown the last result), and not twice within 5 minutes for any caller, the person included (`standard` raises no card in `ask` mode, so the gap is the limit: an ask inside it starts nothing and answers `recent` with the last result); never in Private mode or with no provider, where it says so and asks and writes nothing. The reply and the kept result hold only each proof's state, the first run's words for it, the time taken and, for a failure, the reason: no window title, file name, desktop text or model output. The last result is kept in the shell's state directory (`proofs/last.json`, private) and `describe shell` › `proofs` is `never`, or `at`, `age_secs`, `build`, `passed`, `of` and `lines` (id, label, state, words) |
| shell | `set_update_channel` | sensitive | stored configuration: decides where every later update comes from |
| shell | `apply_update` | dangerous | replaces the system |
| shell | `installer_set`, `installer_go_to` | standard | driving the installer's own screens; confirming that macOS may be erased is not a field of `installer_set` |
| shell | `installer_choose_target`, `installer_erase_macos` | sensitive | decide which partition the install writes, or switch it to erasing a disk; confirm that a disk holding macOS may be erased (its name typed again). Both explain one call: the card names the device |
| shell | `installer_install`, `installer_reboot` | dangerous | writes the disk; ends the session. `installer_install` explains one call: "Install into /dev/sda4 (199 GB, YANTRIK, FAT32); nothing else changes", or "ERASE /dev/sda, which holds macOS". While an install runs, and once it has ended well, every installer action that changes the form or starts an install refuses (`blocked_by` says so first, and the install card starts "Refused:"); `installer_reboot` works when no install runs and the installer is on the installing step at 100 % or on the installed step, from any screen: the clock that brings "installed" is the shell's, not the installer screen's. The automatic restart is not: its ten seconds count only while the installer's screen is shown (leaving it puts the count back to 10, so a person who is writing or browsing is not restarted), and elsewhere the way back to the installer says "Installed · restart when you are ready". `installer_reboot` is the explicit restart and keeps the rule above |
| shell | `run_recipe` | sensitive | starts agents |
| shell | `answer_recipe`, `pause_recipe`, `resume_recipe`, `cancel_recipe` | standard | steering a run already started |
| shell | `new_agent`, `hand_off` | sensitive | starts an agent, with what that costs and whatever reach the role carries |
| shell | `send_to_agent`, `stop_agent` | standard | talking to, or stopping, an agent the person started |
| shell | `read_agent`, `show_agent`, `show_workroom` | safe | reads and showings; `show_workroom` changes the Agents page and nothing about any agent, and is held while an approval card waits |
| shell | `mind_desk` | safe | what the Mind desk around Mind View shows (#1023): the Mind it follows by name and state, one tool's name, counts, a model label and a kind of account, and no line a Mind said it is doing. Reads, changes nothing, takes only how long to wait. Answered only to the one desk process the shell started (its pid and start time, from the kernel), and to nothing else |
| shell | `mind_desk_stop` | standard | the desk asks the *person*, on their own desktop, whether to stop the Mind it shows; it stops nothing, and only that card's Allow runs `stop_agent`. Same peer rule, and only for the Mind the desk's snapshot shows |
| shell | `mind_desk_open_agents` | safe | the person's Agents screen from the desk: same peer rule, only while Mind View is in front, at most once every ten seconds |
| shell | `agent_run`, `agent_input` | sensitive | arbitrary commands; typing into a live shell |
| shell | `agent_job`, `agent_kill` | standard | reading a job's state; ending a job the caller's token owns |
| shell | `request_approval`, `approval_status`, `consume_approval`, `set_mind_mode`, `record_unasked_action`, `show_mind_audit`, `close_mind_menu` | safe | the approval machinery itself, which must never act; `set_mind_mode` refuses every loosening, so it can only tighten |
| shell | `approvals_test_state` | safe | whether a test run has turned approval cards off, without `describe shell` (a mind's describe taints it): `{"on", "expires_in_secs", "means"}`, exactly what `describe shell` publishes under `approvals_off_for_test`. No arguments, holds nothing of the person's, any caller may read it, and it changes nothing; it is not a private read in `yos-mcp` |
| shell | `open_switcher`, `switcher_move`, `switcher_cancel` | safe | drawing the window overview (Super+Tab; Alt+Tab is labwc's own cycling and not this), moving its selection, putting it away; nothing is switched. Cancel gives the previous window back only when no card waits |
| shell | `switcher_commit` | standard | brings the selected window in front of the shell, as `focus_window` does; a window that has closed is taken off the card and the answer says so |
| shell | `open_today`, `close_today`, `open_quick_settings`, `close_quick_settings`, `open_power_menu`, `close_power_menu`, `open_clipboard`, `close_clipboard`, `open_cheat_sheet`, `close_cheat_sheet` | safe | showing or putting away the bar's panels (Today, Quick Settings, the power menu, the clipboard) and the keyboard cheat sheet; opening the power menu powers nothing off, choosing an entry is the person's |
| shell | `power_sleep` | sensitive, deferred | suspend, or hibernate where logind offers it (`describe shell` › `power.hibernate_offered`); the session is kept, the machine stops answering. Answers when logind has accepted the request |
| shell | `power_off` | dangerous, deferred | log out, restart or shut down: ends every program and every mind at work. Refused while minds are working unless `even_if_minds_working` is true; the refusal says how many. Answers when logind has accepted the request, before anything has stopped |
| shell | `send_mail` | sensitive | a question and not a way to send: the card for a mail leaving the machine (every recipient, the whole subject and the whole body, each quoted; a mail the card cannot show whole is refused, not clipped). The shell sends nothing; the mind asks, waits for the person's Allow, spends it with `consume_approval`, and sends the mail itself. Cannot be undone, so every mode but full bypass raises the card and plan refuses |
| arcade | `new_character`, `new_game`, `update_game`, `update_character`, `build`, `play`, `verify`, `screenshot` | standard | editing and building library content, editable again |
| arcade | `delete` | sensitive | destroys the one named game |
| calendar | `events_between` | safe | a read: events from `from` to `to` (ISO dates, inclusive, at most 62 days) straight from the store, with date, start, end, title, location; no view changes |
| calendar | `select_day`, `show_month`, `go_to_today`, `set_view` | standard | moving around the calendar |

| calendar | `add_event`, `update_own_event`, `delete_own_event` | standard | content, paired: what `add_event` writes, `update_own_event` moves and `delete_own_event` takes back — the caller's own events, by the #201 record |
| calendar | `update_event`, `delete_event` | sensitive | reach any stored event — the person's own, a Google-synced one, another caller's — so the person sees a card (#332); a delete has no trash, and its description says the event is not recoverable |
| containers | `refresh`, `start`, `show_logs`, `show_tab` | standard | reads, and starting what is stopped; `show_tab` switches the window between containers, images and volumes, as `describe.tab` reports it |
| containers | `stop`, `restart` | sensitive | interrupts what the container was serving |
| containers | `remove` | dangerous | the writable layer goes with it |
| documents | `find`, `show` | safe | reads |
| documents | `open`, `new`, `save`, `save_as`, `set_content`, `append`, `replace_all`, `export_markdown` | standard | content in the app's own library in ~/Documents, every step editable again |
| download-manager | `pause`, `resume`, `retry`, `verify`, `pause_all`, `resume_all`, `clear_completed`, `open_folder` | standard | steering the queue |
| download-manager | `add`, `cancel` | sensitive | `add` fetches a URL the caller chose and writes the result as the person, and an agent saves only where it may write a file at all; `cancel` ends a transfer in flight and deletes the partial file |
| email | `open_message`, `select_folder`, `search`, `mark_read`, `flag`, `compose` | standard | reads and a draft; `send` is deliberately not published — mail that has gone cannot be taken back |
| email | `begin_google_sign_in` | sensitive | puts a full-access consent screen in front of the person, unasked |
| image-viewer | `open`, `show`, `next`, `previous`, `rotate`, `flip`, `fit`, `toggle_info`, `library`, `search`, `select` | standard | Photos. `library` shows the wall of all pictures, `search` asks it (a name, a folder, a day) and `select` chooses one; a mind is told only of pictures it may already read, and one refusal covers "not there" and "not shown". Showing pictures: `rotate` and `flip` turn and mirror what is on screen (the toolbar's own path), the file is unchanged and the next picture is shown as stored; `fit` is the fit button, back to the whole picture from a zoom |
| music | `play`, `pause`, `next`, `previous`, `seek`, `set_volume`, `play_file`, `rescan` | standard | playback through mpv, answered with mpv's own report once it has done it; `play_file` takes an agent's path only in the person's home outside its protected places, and an agent is told no path it could not read |
| network | `refresh`, `wifi_scan` | standard | reads that trigger a radio scan |
| network | `wifi_connect`, `wifi_forget` | sensitive | changes what the machine joins; forgetting deletes a stored credential |
| network | `wifi_disconnect`, `wifi_radio` | dangerous | on a machine reached over Wi-Fi, takes away the channel the undo would travel on |
| notes | `new_note`, `open_note`, `set_title`, `append`, `search`, `set_folder`, `notebook`, `tags`, `save`, `restore`, `copy`, `reload`, `preview`, `focus`, `undo`, `redo` | standard | library content, with `undo` beside it |
| notes | `read_notes` | safe | a read: the text of the notes matching `query` (or all, never the Trash), newest first, one page under 3,400 characters with each text cut at 700; `skip` takes the next page, which the answer names. Being `safe`, a phone turn or a read-only role reads the library unasked; anything that sends it on is still sensitive and asks |
| notes | `set_content`, `trash`, `import`, `export` | sensitive | replaces a note's whole body; moves things in and out of the library and the filesystem |
| notes | `keep_mine_as_copy`, `take_theirs` | sensitive | resolve an outside change to the open note (`describe.outside` is `conflict` or `deleted`): the window's text becomes a new note and the window moves to it, or the file's text replaces the window's after the window's is kept as a note of its own. Either way the window's text is written first and the other program's file is never written; they are the outside bar's *Keep mine as a copy* (*Save as new*) and *Take theirs* |
| notes | `compare` | safe | a read: the window's text beside the file's, read-only, both in the answer (each cut at 1,500 characters, said when cut) with the first line where they part; nothing is written. The bar's *Compare* |
| notes | `restore_draft` | sensitive | puts the unsaved text Notes kept from before it closed (the one the recovery bar shows, first in `describe.recovery`) back into its note, opens it and saves it; the text the note holds is replaced. When the note's file changed since the text was kept, nothing is replaced: the note opens with `describe.outside` `conflict` (or `deleted`) and the outside choices apply. The recovery bar's *Restore* |
| notes | `discard_draft` | dangerous | throws away the unsaved text Notes kept from before it closed (the one the recovery bar shows, first in `describe.recovery`): it was the only copy, and cannot be got back. The note stays as its file holds it. The recovery bar's *Discard* |
| notes | `open_in_new_window` | standard | shows a note (the focused window's, or the one `title` names) in a new window of its own; both windows show the same note, so an edit in either is in both, each window keeps its own undo history, and closing one of them asks nothing. Nothing is copied or saved. The new window is the focused one afterwards, and every other action acts on the focused window's note (`describe.focused_window`; `describe.windows` lists each window and its note). The note header's *Open in new window*, and Ctrl+Shift+N |
| presentation | `open`, `show`, `save`, `save_as`, `new_deck`, `add_slide`, `set_slide`, `move_slide`, `go_to`, `next`, `previous`, `presenter_view`, `export_markdown` | standard | deck content, editable again |
| presentation | `delete_slide` | sensitive | takes the slide and its contents off the deck |
| snippets | `open`, `search`, `show` | safe | reads; an agent's `search` matches titles, tags and language, never a snippet's code, and `describe` carries no line of any snippet's code and no line count. The person's own search query and its match count over code do show in `describe` while it stands (Private mode hides them) |
| snippets | `new`, `save`, `copy`, `toggle_favorite`, `import` | standard | library content, paired verbs; an agent's `import` names only a file in the person's home outside its protected places (`home_paths`, as Images' `open`); `new`, `save`, `open` and `copy` answer with neither the code nor its length, and an agent's `copy` runs only as a call the person allowed on a card: the clipboard is where an agent could read the code back |
| snippets | `delete` | sensitive | no trash |
| spreadsheet | `get_range` | safe | a read: what was typed in a range of cells and what each works out to, at most 2,000 cells at a time; a sheet the person opened from a place an agent may not read is not read back to one |
| spreadsheet | `set_cell`, `select`, `undo`, `redo`, `open`, `save` | standard | cell content, editable again with `undo`; `open` is refused while there are unsaved changes; `save` writes a NEW `.csv` and never replaces a file; every path an agent names is held to `home_paths` |
| spreadsheet | `save_over` | sensitive | replaces the file already at the path, and what was in it is lost |
| studio | `refresh` | safe | reads |
| studio | `generate`, `variations` | standard ⇄ sensitive | regraded at runtime: `standard` to a model on the machine, `sensitive` when the backend sends the prompt to a hosted service |
| studio | `set_backend` | sensitive | stored configuration: written into the settings file, it decides where every later prompt goes and which credential goes with it (the `api_key_env` it names is sent as a bearer token to the `base_url` it names); the person's alone: every call from an agent is refused ("Changing where Studio sends prompts is the person's choice; ask them to edit ~/.config/yantrik/studio.json."); the person's own call and the file `studio.json` are unchanged |
| studio | `upscale`, `open`, `delete`, `cancel`, `cancel_all` | standard | library content and job steering |
| system-monitor | `sort_processes`, `filter_processes` | standard | view state |
| system-monitor | `kill_process` | dangerous | ends what somebody else is running |
| terminal | `run`, `send_input`, `new_tab`, `open_directory` | sensitive | arbitrary commands. A Mind's (a call with an agent token) go to a Terminal window of its own, `terminal#N`, never the person's: `run` is the agent's own terminal (`shell.agent_run`), the rest go to `terminal#N`, which `new_tab` and `open_directory` open first if it has none. A call with no agent token (owner 0, such as the in-process companion) is refused: it has no window of its own |
| editor | `new`, `open`, `save`, `save_as`, `show`, `close`, `cancel`, `find`, `find-next`, `find-prev`, `replace_text`, `replace`, `replace-all`, `append`, `undo`, `redo`, `select_tab` | standard | buffer and file content, `undo` beside it; `close` refuses unsaved changes rather than deciding about them. Each `describe.tabs[i]` carries `opened_by` (`"person"`, or `"agent"` for a call with an agent token; the runtime gives a handler no agent name) and `opened_by_you` (`true`/`false` against the caller of that describe or act, compared by a digest of its token; `null` for a mind-account `describe`, which carries no token). Tabs open, and every edit (`append`, `set_content`, `replace`, `undo`, typing) is allowed, only while the open tabs hold at most 64 MiB of text between them, each tab counted at the larger of its text and its saved copy (at most 128 tabs; it was a fixed eight); an edit past it is refused with the tab unchanged. A tab restored from drafts is the person's; who opened a tab is never written to the drafts file. The refusal to open names the caller's oldest saved tab as `select_tab index=N` then `close`, never a modified one, or says none were opened by the caller and names the oldest saved tab the person could close. An agent's `close` of a tab the person opened with unsaved changes, or with changes `undo` set aside in `redo`, is refused. `close` and `discard` name a hidden tab `(hidden)` in their answers. Added after a mind on VM 520 closed the person's saved tab to make room (4 October) |
| editor | `read` | safe | a read of tabs already open: the tab in front or another by number (`tab`), one page under 3,400 characters from `from_line`; the answer names the next call. It takes no `path`: a safe read runs unasked in plan mode, phone turns and read-only roles, and a path would reach every text file in the home, so a file not yet open goes through `open` (standard) first. `describe.content` stops at 4,000 characters and now says so (`content_cut`, `read_with`), as does `open`'s answer. Added after a mind on VM 520 could not read a 9.5 KB spec (4 October) |
| editor | `discard`, `set_content` | sensitive | throws work away; replaces the buffer wholesale |
| weather | `refresh` | standard | fetches again, stores nothing |
| weather | `show_location` | standard | a showing: moves an already-saved place onto the screen — the prefs line it touches is which place was being shown, not what is saved |
| weather | `add_location` | sensitive | **regraded (#48)**: saves a place into `~/.config/yantrik/apps/weather/settings.json`, still saved after a restart |
| weather | `set_units` | sensitive | **regraded (#48)**: the stored unit choice decides the units every future reading arrives in |
| weather-service | `set_location` | standard | moves which place describe reports on (conditions and daily forecast); remembered in memory for this run only; the service writes no file — the app's `add_location` is the storing one |
| system-monitor-service | `find_process` | safe | reads |
| system-monitor-service | `kill_process` | dangerous | ends what somebody else is running |
| notifications-service | `notify`, `dismiss`, `dismiss_all`, `mark_read` | standard | a notification changes nothing and reaches nowhere outside this machine |
| blender | `new_scene`, `add_primitive`, `delete_object`, `transform`, `set_material`, `set_camera`, `set_light`, `import_model`, `set_render`, `screenshot` | standard | scene content, editable again |
| blender | `render`, `save`, `open` | sensitive | writes files on the machine; `open` replaces the scene in front of the person |
| blender | `run_python` | dangerous | arbitrary code can do anything the person can |
| libreoffice | `read_text`, `read_cells` | safe | reads |
| libreoffice | `open`, `write_text`, `write_cells`, `save_as`, `export_pdf`, `close` | standard | nothing reaches the disk until `save`; `save_as` and `export_pdf` refuse a path where a file already is, and `close` refuses unsaved changes |
| libreoffice | `save` | sensitive | replaces the file the document came from |

The walk also looked at, and left: `weather.show_location` (a showing — regrading it would make
"show me London" a card, and the issue named only the two that store); `shell.set_mind_panel` and
`shell.lock` (showing, and #215); the approvals surface (its seven `safe`s are the tested
security property that the surface which asks can never act); and every first-party `save`
(content in the app's own library, against LibreOffice's `save`, which replaces an outside file
the document came from). Two places grade the same verb differently, and the walk left both:
studio's `delete` stays `standard` while arcade's is `sensitive`, though both move to the Trash —
arcade's author graded a built game as work somebody asked for, the way Notes grades its own
`trash` — and `files_delete` (`dangerous`, no trash) sits beside `files_trash_selected`
(`standard`, recoverable). None of the four writes configuration, so none is #48's rule; whether
every trash-move of finished work deserves a card is a judgement for its own issue.

### The methods a service answers beside the gate

Every grade above is enforced in the `app.act` dispatch. A service also answers **its own**
JSON-RPC methods on the same socket — `sysmon.kill_process`, `network.wifi_connect` — and those
meet no gate at all: a caller that speaks JSON-RPC directly can use the method instead of the
action, and the ceiling, the mind's mode and the grant are no part of it (#161). Beside the
`dangerous` `kill_process` action, which nothing runs without a grant, the raw method signals any
pid it is handed; beside the `sensitive` `wifi_connect` action, the raw method joins any network.

Leaving them open is deliberate, and it ends at #43. These methods are not back doors somebody
forgot; they are the doors the desktop itself walks in through. System Monitor's End button
delivers its SIGTERM by calling `sysmon.kill_process`; every app that raises a notification goes
through an app-runtime helper calling `notifications.add`; the shell's own notification wire
polls `notifications.since`. Until a service can tell the person's own window from any other peer
on the socket — which is what #43 gives it — gating the method would deny the person's own
buttons. So each one is listed here instead: every method every service answers, whether it
changes anything, and the graded `app.act` action that does the same thing where one exists.
`tests/service-methods` walks each service's dispatch and fails when a method has no row here, or
a row here has no method behind it, so a new method — mutating or not — cannot join a service
until somebody has written down what it is beside the gate.

Two services took an interim step in the meantime (#332): the calendar and network sockets answer
their raw methods only to a process the kernel's peer credentials identify as one of the desktop's
own binaries — `/proc/<pid>/exe` pointing at a `yantrik-*` program — and refuse anything else with
a sentence pointing at `app.act`, which still answers any caller under the ceiling, the mode and
the grant. That is a check of the executable, not of the person: code running as the same user can
be the shell's own child and wear its name, so the #154 limits stand, and what each method is
worth stays with #43. The table below lists every method all the same — a peer check is not a
grade, and it records what stands beside both until the methods themselves can be gated.

Three more took the same step for the methods that change something (#161): System Monitor's
`sysmon.kill_process`, every Notes method that writes a note, and every Email method that sends,
moves, deletes, marks or stores (`email.send_message` has no graded door at all, on purpose). They
answer `yantrik` (the CLI), the shell and every app (`yantrik-*`) and the services (`*-service`),
the check `yantrik_ipc_transport::owner::desktop_programs_only` makes, and refuse anything else
with `-32001` and a sentence pointing at `app.act`. Their reading methods stay open to any caller:
they change nothing, and probes and scripts read them. Notifications, a11y and the rest are
unchanged for now: `yos notify` calls `notifications.add` itself, and `scripts/a11y-probe.sh`
calls `a11y.act`.

<!-- service-methods: kept honest by `python3 -m unittest discover -s tests/service-methods`, which reads every service's dispatch and holds the two lists together. `read` changes nothing that outlives the call; `change` does. -->
| Service | Method | | Gated `app.act` beside it | What it is, and who calls it |
| --- | --- | --- | --- | --- |
| system-monitor | `sysmon.snapshot` | read | — | the machine's numbers; the window polls, and the surface's `describe` reads the same |
| system-monitor | `sysmon.processes` | read | — | the process list, sorted and capped; the window polls |
| system-monitor | `sysmon.kill_process` | change | `kill_process` (service surface) — dangerous | SIGTERM to one pid. The window's End button calls the method; Force Kill is SIGKILL and goes local, because the method takes no signal |
| network | `network.interfaces` | read | — | what the Network Manager window draws; it polls these six |
| network | `network.status` | read | — | |
| network | `network.dns` | read | — | |
| network | `network.wifi_state` | read | — | |
| network | `network.wifi_known` | read | — | |
| network | `network.firewall` | read | — | |
| network | `network.wifi_scan` | change | `wifi_scan` (app) — standard | asks the radio to rescan; both doors share one gate of at most one rescan per ten seconds (#332) |
| network | `network.wifi_radio` | change | `wifi_radio` (app) — dangerous | turns Wi-Fi off; on a machine reached over Wi-Fi, takes away the channel the undo would travel on |
| network | `network.wifi_connect` | change | `wifi_connect` (app) — sensitive | joins a network, storing the credential |
| network | `network.dns_set` | change | none | writes the machine's resolvers. The gated door is the companion's `network_dns_set` tool (sensitive), not an action |
| network | `network.wifi_disconnect` | change | `wifi_disconnect` (app) — dangerous | leaves the joined network |
| network | `network.wifi_forget` | change | `wifi_forget` (app) — sensitive | deletes a stored credential |
| calendar | `calendar.events` | read | — | the Calendar app's model; it reads these three |
| calendar | `calendar.get_event` | read | — | |
| calendar | `calendar.revision` | read | — | |
| calendar | `calendar.gaps` | read | — | counts what a listing leaves out (files it could not read, events that repeat, and any file past the 20,000 read or over 1 MB or not a regular file); the direct lane says "nothing" and "free" of a whole calendar only |
| calendar | `calendar.create_event` | change | `add_event` (app) — standard | writes an event file |
| calendar | `calendar.update_event` | change | `update_event` (app) — sensitive, `update_own_event` (app) — standard | rewrites an event file; the app's split of #332/#201 decides which of the two a caller gets |
| calendar | `calendar.delete_event` | change | `delete_event` (app) — sensitive | removes the file the event lives in; no trash |
| calendar | `calendar.upsert_remote` | change | none | stores what a CalDAV sync fetched; the companion's sync is the graded door in front of it |
| notes | `notes.list` | read | — | the library, enumerated |
| notes | `notes.get` | read | — | one note |
| notes | `notes.search` | read | — | full-text over the library |
| notes | `notes.create` | change | `new_note` (app) — standard | writes a note file. **No caller on the desktop**: the Notes app keeps its own library folder |
| notes | `notes.update` | change | `set_content` (app) — sensitive | rewrites a note file. No caller on the desktop |
| notes | `notes.delete` | change | none | removes the note file outright — no trash; the app's `trash` (sensitive) is the recoverable one. No caller on the desktop |
| notes | `notes.set_pinned` | change | none | rewrites the note's pinned flag. No caller on the desktop |
| notes | `notes.set_tags` | change | `tags` (app) — standard | rewrites the note's tags. No caller on the desktop |
| notifications | `notifications.list` | read | — | the centre's contents. To any caller but the desktop, a mind's notice comes without its feedback, evidence or button |
| notifications | `notifications.since` | read | — | what changed since a revision; the shell's notification wire polls it. Redacted as `list` is for any caller but the desktop, and without the harness bindings |
| notifications | `notifications.add` | change | `notify` (service surface) — standard | stores and shows one notification. Every app's notify goes through an app-runtime helper that calls this method |
| notifications | `notifications.dismiss` | change | `dismiss` (service surface) — standard | takes one off the screen. A mind's notice is refused to any caller but the desktop |
| notifications | `notifications.dismiss_all` | change | `dismiss_all` (service surface) — standard | takes them all off; from any caller but the desktop, minds' notices stay |
| notifications | `notifications.mark_read` | change | `mark_read` (service surface) — standard | clears the unread badge; from any caller but the desktop, minds' notices stay unread |
| notifications | `notifications.action` | change | none | invokes a notification's button and tells the sender. The shell calls it when the person clicks; the click is the authority, which is why there is no action |
| notifications | `notifications.notice_feedback` | change | none | records the person's feedback on a mind's notice (and, for "Never this kind" / "Inbox only", their settings). Refused to any caller but the desktop: the press on the card is the authority |
| notifications | `notifications.notice_shown` | change | none | records that the shell toasted a notice, showed it in For you, or opened its button. Desktop only |
| notifications | `notifications.notice_feedback_poll` | change | none | one harness's pending feedback, advancing its durable cursor past what it acknowledged. Desktop only: the harness host asks on the harness's behalf, naming the account and program the harness id is bound to |
| notifications | `notifications.initiative` | read | — | the person's initiative settings (design/initiative-inbox-2026-10-16.md) |
| notifications | `notifications.initiative_set` | change | none | changes the initiative settings. Desktop only: Settings → Harnesses → Initiative is the authority |
| notifications | `notifications.notice_brief` | change | none | the shell says a meeting brief is ready; the service posts the calendar's own notice for it and grants the interrupt itself, as for the calendar's reminders (`{event_id, title, start}`). Desktop only; the notice only opens the event |
| notifications | `notifications.notice_prepare` | change | none | the shell's agenda says an event is soon and a linked note still has open items; the service posts the "prepare for what's next" card (family `discovery`) and grants its attention through the same path as every card (quiet hours, the family's On / Inbox only / Off, the day's two interrupts), once per event, useful until the event starts. Desktop only; nothing is stored while Settings → Initiative "prepare" is off |
| notifications | `notifications.notice_prepared` | change | none | a "Prepare for me" job finished, stopped or hit its cap; the service posts its "Prepared for …" card (family `discovery`: the line, the folder under `Documents/Prepared`, whether `summary.md` exists, and what did not happen) with Open summary, Open folder and Discard, and grants its attention through the same path as every card (quiet hours, the family's On / Inbox only / Off, the day's two interrupts). Desktop only; the shell checks the folder's shape when a button is pressed; nothing is posted while "Prepare for me" is off |
| notifications | `notifications.notice_mail` | change | none | what the person's mail should show now, always the whole set: `{kind: "set", order: {generation, count}, cards: [{thread, rev, title, why, interrupt, mail}], more: {rev, title, body} or null}`. The service makes the mail cards it shows equal to the set, idempotently: a card or summary whose id (`mail:<thread>-<rev>`, `mailmore-<rev>`) is already held is left alone (also when the person swept it away), another rev takes its place, and every other mail card goes (none is kept, none is archived, and what goes is named in the poll, `notifications.since` `removed`). `order` only grows (the switch's generation, then a count): an older set is refused, `{refused: "older", last}`, and changes nothing. It answers `{held, swept, complete}`; `complete` only once its file is saved. Attention is granted through the same path as every card (quiet hours, the day's two interrupts; a mail asks to interrupt once, ever, by `mail`). Nothing expires on the service's clock: a card leaves when what is wanted leaves it. Titles and reasons are sentences the shell's plain code makes from a closed list and counts; no word of a mail. A mind sees that mail cards exist (`describe shell` gives a count, `mail_cards`, in `notifications` and in the inbox), never their id, title, time or grant. Desktop only |
| notifications | `notifications.notice_question` | change | none | the shell's question book says a follow-up is due ("How did the interview go?"); the service posts the card (family `question`: the question, its answer buttons, Skip and "Don't ask about this kind of thing") and grants its attention through the same path as every card (quiet hours, the family's On / Inbox only / Off, the day's budget), once per event. Desktop only; the shell decides when, after the urge gate and ten quiet minutes; the service stores and shows words |
| notifications | `notifications.notice_unbind` | change | none | forgets which account and program a harness id belongs to, so the next notice under it binds it afresh. Desktop only: the person presses Forget in Settings → Harnesses → Initiative |
| email | `email.accounts` | read | — | the configured accounts, secrets stripped |
| email | `email.oauth_status` | read | — | where a sign-in stands |
| email | `email.test_account` | read | — | dials the account's server to check the credentials; changes nothing |
| email | `email.list_folders` | read | — | the mailbox tree; the Email app reads these four |
| email | `email.list_messages` | read | — | |
| email | `email.get_message` | read | — | |
| email | `email.search` | read | — | |
| email | `email.import_password` | change | none | shell only, verifies a legacy companion password account by signing in from the vault without sending mail. A conflicting account is left alone |
| email | `email.save_account` | change | none | writes the account configuration and keeps its password in the credential vault (never in the file). The app's settings screen calls it |
| email | `email.remove_account` | change | none | forgets an account and its password in the credential vault; a shut vault refuses, so nothing is left behind |
| email | `email.vault_opened` | change | none | answers the shell only: the credential vault has opened, so the service retries what it was waiting for. Changes nothing a caller can choose |
| email | `email.oauth_begin` | change | `begin_google_sign_in` (app) — sensitive | starts the OAuth dance: a browser opens on a full-access consent screen |
| email | `email.oauth_cancel` | change | none | abandons a sign-in in flight |
| email | `email.send_message` | change | none | **sends mail.** The app publishes `compose` and deliberately never `send` — mail that has gone cannot be taken back — but the method sends |
| email | `email.send_asked` | change | `send_mail` (shell) — sensitive, asked in every mode but full bypass | **sends mail an agent asked about.** The caller hands over the id of the card's Allow; the service spends it itself, bound to the exact mail (account, to, cc, bcc, subject, body), and delivers only if the shell accepts. No peer rule: the grant is the gate (#1348) |
| email | `email.mark_read` | change | `mark_read` (app) — standard | sets the read flag on the server |
| email | `email.mark_starred` | change | `flag` (app) — standard | sets the star |
| email | `email.move_message` | change | none | moves a message between folders on the server |
| email | `email.delete_message` | change | none | deletes a message on the server |
| a11y | `a11y.windows` | read | — | the foreign window list |
| a11y | `a11y.describe` | read | — | one window's control tree. A password field, or a field whose role is unknown (`typing::is_secret`, the watcher's own rule), keeps its role and name but its text is never asked for, not even its length; `secrets_left_out` counts them. `cut` is true when the walk stopped at its limits (120 elements, 3000 visits) or any text was shortened to 400 characters, so a partial tree is not taken for the whole |
| a11y | `a11y.status` | read | — | whether AT-SPI is answering |
| a11y | `a11y.now` | read | — | what is on screen (windows, the one in front, where the focus is), from the model the service keeps current. No application is asked. Says `complete` (false when the watcher refused, skipped or was cut short on anything, or has not yet listed everyone; `incomplete` counts why: look at the screen instead) and never promises that a hostile program on the bus cannot delay a window. Refused while the person is private |
| a11y | `a11y.since` | read | — | what changed after a cursor, waiting up to 30 s for the first change. Says that something changed and where, never the text or how much of it; typing is told as "text is changing in this window" in 2 s steps, never when in a step, and nothing at all while a password field or a field of unknown role has the focus (also when the focus is not known: after a gap, a private time or a bus that went away). A retitle from an application with an editor focused is told on the same 2 s step. Every page carries `complete` and `incomplete` as `a11y.now` does, and a change of `complete` is an event (`completeness_changed`). Refused while the person is private |
| a11y | `a11y.act` | change | none | clicks and types in somebody else's window. The graded door is the companion's `window_action` tool (standard), not an action |
| weather | `weather.current` | read | — | the forecast; the Weather app fetches these seven. `current`, `hourly` and `daily` remember the asked-for place in memory for this run — the same remembering the surface's `set_location` (standard) does |
| weather | `weather.forecast` | read | — | everything about a place in one answer (current, hours, days, alerts, air quality), from one provider call; what the Weather app on the framework fetches. Remembers the asked-for place in memory for this run, as `current` does |
| weather | `weather.hourly` | read | — | |
| weather | `weather.daily` | read | — | |
| weather | `weather.alerts` | read | — | |
| weather | `weather.air_quality` | read | — | |
| weather | `weather.suggest` | read | — | |
| weather | `weather.geocode` | read | — | |
| perception | `perception.since` | read | — | the kernel's account of what is happening, long-polled; root-only socket |
| perception | `perception.snapshot` | read | — | counts, sources, uptime |
| perception | `perception.scope` | read | — | what it may see and what the kernel is enforcing |
| perception-journal | `journal.status` | read | — | the stored-observation journal's state |
| perception-journal | `journal.since` | read | — | stored observations since a sequence |
<!-- /service-methods -->

The `none`s are the point of the table, and they are not all the same `none`. `email.send_message`
is a door the app deliberately does not have — `send` is unpublished because mail that has gone
cannot be taken back — yet the method sends, and that is exactly the asymmetry #161 is about.
`notes.delete` removes a file outright beside an app whose own deleting goes to Trash; and all
five notes writers have no desktop caller at all, the Notes app keeping its library folder itself
— they are candidates for deletion, or for a gate, the day #43 lands. Until then they at least
stay inside that folder: a note id is one plain file name there, and an id that is a path
(`../../x`, `/home/…`) is refused, where it used to reach any `.md` file the person owns.
`notifications.action` and
`calendar.upsert_remote` are methods whose only caller is the desktop acting for the person — a
click, a sync — and are listed so that when #43 can tell callers apart, the choice about each one
is already written down. Nothing in this section changes a grade or a gate decision; it records
what stands beside them until the methods themselves can be gated.

## Threading

Both closures run on the UI thread, because that is the only thread allowed to touch a Slint
window. The RPC server runs on its own thread and hands work across with
`slint::invoke_from_event_loop`, then waits on a channel with a three-second budget
(`app did not answer within 3s`, `-32000`, when the window is stuck).

An action that would take real time must not run inline. Do what the app's own button does and
hand off to a worker, and declare it with `.defers()` so it publishes `settles: later` and answers
`settled: false`. When the caller is owed the *result* of that time — an exit code, not "started" —
hand the rest of the answer to `control::answer_later`.

## Sockets and names

`app-<id>.sock` for an app, `<id>.sock` for a service, in the first directory of the chain
`$XDG_RUNTIME_DIR/yantrik` → `/run/yantrik` → `/tmp/yantrik-<uid>` (spec §2). notes-service stores
notes; the app is the window someone is looking at. They must not share a socket.

The id is the app's own name, not its binary's: Container Manager publishes `containers`. It is
also `container-manager` in `/opt/yantrik/bin`, in the launcher and in `open_app`, so its
`.desktop` file says so (`X-Yantrik-Aliases`, below), the shell links each alias at the socket the
app binds, and `yos ls` shows them beside the app. A symlink rather than a second listener, because
it is one surface.

### A Mind's own Terminal window (`terminal#N`)

A Mind that opens the Terminal gets a window of its own, never the person's (#1742).
`open_app terminal` from a Mind (an agent the shell can name) starts a **new** Terminal process:
its own files (`$YANTRIK_HOME`), its own instance (`$YANTRIK_PROFILE=i<N>`, so the socket is
`app-terminal.i<N>.sock`) and the name `terminal#N`, N from 2 (the person's is `terminal`, 1). The
answer says the name (`describe_as`). A Mind that has a window open and asks again is given that
one, not another. `yos ls` lists each as `terminal#N`, with who opened it; `describe terminal`
with no number is the person's window, and `describe terminal#N` / `act terminal#N <action>` take
the number.

- With an agent token, `yos-mcp` sends a Mind's Terminal acts to that Mind's `terminal#N`, never the
  person's. A plain `terminal` goes to the window the bridge learned of: `send_input`, `new_tab`,
  `open_directory`, `set_layout`, `split_pane`, `focus_pane` and `set_opacity`. `run` is the one
  exception: a plain `terminal` `run` is the agent's own terminal (`shell.agent_run`, its exit-code
  answer), and a `run` that names `terminal#N` runs in that window. The bridge learns its Mind's
  window from every `open_app terminal` answer that passes through it, and a Mind that names
  `terminal#N` is sent there whatever the bridge has learned (the window's own check decides).
  `new_tab` and `open_directory` open the window first when it has none; the other acts, with no
  window known, answer that there is none (as an error) and do nothing. A window found closed (no
  socket when its grade is read) is forgotten and answered the same way.
- A window act is bound to `terminal` at instance N on all three sides. The command, taint and
  grading rules see the folded `terminal`. The card (`request_approval` accepts only `terminal#N`,
  N from 2 to 9999 with no leading zero) says "This is for Mind Terminal window N, not your Terminal." (it claims no owner). The grant and any session rule made from that card are bound to `terminal#N`, and the
  window spends as `terminal#N` (`grant_app_for`), so a grant is spent only by that instance. The
  window's own gate looks session rules and the administrator's standing rules up under the same
  name (`gate::decide_as`, the registry's `set_rule_app`), so a rule made from a `terminal#2` card
  is honoured by window 2 only, and a rule for the person's `terminal` by no Mind window; the
  grade, ceiling and always-asked checks keep reading `terminal`. Any
  other `<app>#…`, `terminal#0`, `terminal#1` and `terminal#02` included, is refused up front with
  one sentence: no other app has windows yet. A caller with no agent token (owner 0, the in-process
  companion) has no window and stays refused.
- A Mind's own window works in Mind View too (where a Mind's apps open by default): the person sees
  it read-only, its own Mind acts in it, and every other Mind is refused.
- A Mind's window always starts fresh: its folder is removed before launch (or the launch is
  refused), a number whose socket still answers is never given out again, every pane ever started
  in it is the Mind's outside-view shell, and it fails closed without a private `$XDG_RUNTIME_DIR`
  (never `/tmp`; the root is 0700 and each `N` folder must be this account's, not a symlink).
- `window.json` is honoured only in a profile `i<N>` whose file says `instance == N`; anywhere else
  it is deleted and the window stays the person's.
- A Mind's `act` goes only to a window it opened. The person's window refuses every Mind (`new_tab`,
  `open_directory`, `run`, `send_input`, `set_layout`, `split_pane`, `focus_pane`, `set_opacity`),
  and another Mind's window refuses all but its own; the window checks it, not only the shell.
- The window's first shell is the Mind's, in the outside view: every limit of a Mind's tab stays
  (no sudo, no `yos`, only visible folders, no person session).
- The shell leaves the window its number and its Mind's agent token in a private file of its own
  state folder before it starts it; the window reads it once, removes it and keeps only a hash.
- The person's dock click still focuses the person's window. (A person's own "New window" is not
  part of this change.)
- Where the window appears follows Mind View routing as for any app a Mind opens.

A name belongs to whoever is answering on it. A second copy of an app, or a service started twice,
used to take the socket from the running one; now the bind pings first and refuses to start while
anything answers, saying which instance owns the name. Only a socket left by a crashed process is
replaced.

## Findable while closed: the `.desktop` keys

A running surface is found by its socket. A closed one is found by its `.desktop` file — the file
every Debian app already ships — with four keys in its `[Desktop Entry]` group:

```ini
X-Yantrik-Surface=libreoffice
X-Yantrik-Purpose=Documents, spreadsheets and slides: open, read, edit and export them
X-Yantrik-Aliases=writer;calc;impress
X-Yantrik-Adapter=/usr/lib/yantrik/adapters/libreoffice
```

- **`X-Yantrik-Surface`** — the id the surface publishes as `app` and binds as `app-<id>.sock`:
  lowercase words of letters and digits joined by `-`. Anything else is refused (and logged), not
  rewritten.
- **`X-Yantrik-Purpose`** — what the app is *for*, in one line. It is what a mind reads when it
  chooses between apps it cannot see, so write it against the app it is most likely to be confused
  with: Studio's says it *makes* pictures, Images' that it *views* them.
- **`X-Yantrik-Aliases`** — other names, `;`-separated. The shell links each one at the surface's
  socket (`app-<alias>.sock` → `app-<id>.sock`), so `yos describe <alias>` works for any surface,
  whatever it was written with. A name the desktop answers to (`shell`, a screen, a section of
  Settings) or that another app already holds is not handed out twice: ids are settled before
  aliases, and between two apps the first in the catalogue's order keeps a name.
- **`X-Yantrik-Adapter`** — a command that provides the surface for an app that cannot host one
  (LibreOffice through UNO, GIMP through its Python). When the shell launches the app it starts
  the adapter beside it with `YANTRIK_SURFACE=<id>` and `YANTRIK_APP_PID=<pid>` in its environment,
  and sends it SIGTERM when that process exits. It is not started while anything already answers
  on `app-<id>.sock`. An adapter should also exit on its own when the app it drives goes away.

With those keys the app is listed in `describe shell` → `apps` whether or not it is running (name,
`describe_as`, `for`, `aliases`, `title`, `running`), `open_app` opens it by its id, any alias or its
`Name`, a button on one of its notifications reaches it (opening it first if it is closed), an
approval can be asked for its actions, and `yos ls` / `os_apps` show it as `(closed)` with its
purpose. The shell notices a new or changed entry within a few seconds; `act shell refresh_apps`
rescans at once. This OS's own apps declare themselves with exactly these keys
(`apps/desktop-files/`), and get nothing more — the shell's own table is left with only what no
`.desktop` file can say: its screens and sections, the launcher, "whichever browser is installed",
and Blender's addon-and-display check.

## Checking one

```
$ yos check notes
yos check notes  (/run/user/1000/yantrik/app-notes.sock)
  pass  ping        rpc.ping answered "pong" with the id it was sent (… ms)
  pass  describe    answered in … ms, the median of 3 reads (…)
  pass  protocol    protocol 1
  pass  schema      describe matches docs/schema/describe.schema.json
  …
  pass  stale       <action> acting on <stale> → -32602 STALE: this app is at revision …
  0 failed, 0 warned, 15 passed, 0 skipped
```

(The shape of it; `deploy/yantrik-os/yos-selftest.py` runs it against a surface that keeps the
protocol and one that keeps nothing, and the runtime's own tests run it against the real dispatch.)

`yos check <name>` — or a socket path while you are writing one, or `--all` for every surface on the
machine, with `--json` for CI — holds a surface to the spec: the describe against the schema, every
grade on the ladder, every parameter typed, no parameter named like a secret, `protocol` present, the
revision computed as the spec says and steady while the view is, describe under 500 ms, and an
unknown method, an empty action, an unknown action, a missing argument, an undeclared one, one of
the wrong type and a stale `expect_revision` each refused with the right code and the spec's words. It prints what it
saw and exits non-zero on a failure. It never runs an action: every act it sends is one the
protocol's dispatch refuses before a handler (the spec, §10, says how it makes sure).

`scripts/app-control-probe.sh` is now a thin wrapper that runs `yos check` over the surfaces it is
given (or every one that answers). What the old script also did — drive each app through a real
behaviour and look at the result — is what `tests/conformance` does per app, on a live machine.

`scripts/companion-tool-probe.sh` drives the whole chain from outside the shell: socket → companion
RPC → worker → tool registry gate → app socket → the window's own callbacks.

## Surfaces today

Every surface this desktop ships, the other names it answers to and what it is for — generated
from the `X-Yantrik-*` keys in `apps/desktop-files`, so it is the list the shell reads. What each one
publishes right now is `yos describe <name>`; whether it keeps the protocol, `yos check <name>`.

<!-- surfaces: generated from the X-Yantrik-* keys in apps/desktop-files by `YANTRIK_WRITE_DOCS=1 cargo test -p yantrik-ui --bin yantrik-ui the_guide_lists_every_surface` -->
| Surface | Socket | Also answers to | For |
| --- | --- | --- | --- |
| `arcade` | `app-arcade.sock` | — | game making: small JSON specs in, one playable HTML game out |
| `blender` | `app-blender.sock` | — | 3D scenes: model them, light them, render them |
| `calendar` | `app-calendar.sock` | — | events and appointments |
| `containers` | `app-containers.sock` | `container-manager` | Docker or Podman containers |
| `documents` | `app-documents.sock` | `document-editor` | written documents — reports, letters, plans — saved as files in ~/Documents |
| `download-manager` | `app-download-manager.sock` | `downloads` | fetch a URL to a file, with progress |
| `editor` | `app-editor.sock` | `text-editor` | write a new text or code file (new with its text, then save_as a path), or open and edit one by path |
| `email` | `app-email.sock` | — | read and send mail |
| `image-viewer` | `app-image-viewer.sock` | `images`, `image`, `photos` | your pictures: find one by its name, folder or day, and view it |
| `music` | `app-music.sock` | `music-player` | play the music in your library folders, or one sound file, through mpv |
| `network` | `app-network.sock` | `network-manager` | this machine's connections, Wi-Fi and firewall state |
| `notes` | `app-notes.sock` | — | quick markdown notes kept in the notes library, not files you name |
| `presentation` | `app-presentation.sock` | `slides` | slide decks |
| `resident` | `app-resident.sock` | — | whether it is open and at what hour it looks; none of the day's lines |
| `shell` | `app-shell.sock` | — | the desktop itself: screens, windows, files, opening apps, approvals |
| `snippets` | `app-snippets.sock` | `snippet-manager` | reusable pieces of code and text |
| `spreadsheet` | `app-spreadsheet.sock` | `ysheets`, `sheets` | a sheet of numbers and formulas, opened from and saved to CSV files |
| `studio` | `app-studio.sock` | — | make pictures from a sentence, on your own GPU or a hosted service; they land as files |
| `system-monitor` | `app-system-monitor.sock` | `sysmonitor` | CPU, memory, disk and processes |
| `terminal` | `app-terminal.sock` | — | a shell: run commands |
| `weather` | `app-weather.sock` | — | current conditions and forecast |
<!-- /surfaces -->

Beside them, five services answer `app.describe` on their own sockets — `weather`,
`system-monitor`, `notifications`, `network`, `calendar` — and the first three take `app.act` too.
The weather service's describe is the place it last reported on: current conditions in the
summary, and in `state.forecast` the next eight days (today first) — `date`, `weekday`, `min`,
`max` in `state.unit`, `condition`, `precipitation_probability` when Open-Meteo gives one, and
`precipitation_mm`. They come from the same Open-Meteo call as the conditions and are kept with
them, so describe never waits on the network for them. For somewhere else, `act set_location`
with the place, then describe (the act's own answer already carries the new place's state).
Blender's surface is served by a Python addon inside Blender (`apps/blender/addon`), a port of the
runtime's dispatch.

ySheets saves what was typed, formulas included, so a cell of an opened CSV that starts with
`=` (`=HYPERLINK(...)`, `=cmd|...`) is saved back unchanged, and Excel or LibreOffice reads it
as a formula when the file is opened there later.

Windows from other applications are not in this list unless their `.desktop` file declares a
surface (above) — an adapter is how one gets there. The rest publish through AT-SPI, and
`a11y-service` reads whatever the toolkit chose to expose.

## Where a mind's windows go (Mind View)

While the setting `minds open apps in Mind View` is on (the default; only the person can change it),
every window a mind opens is drawn in Mind View and never on the person's desktop. (No app of the
framework opens there at all any more; see the last section.)

- Every launch for a mind clears `DISPLAY`, `WAYLAND_DISPLAY`, `WAYLAND_SOCKET` and `XAUTHORITY`
  and then sets Mind View's own display (`mind_view::Seat::display`; the companion's browser tools
  use the same list, `PERSON_SESSION_VARS`). Mind View without an Xwayland gets Wayland-only
  toolkit settings, so a dead socket fails the app instead of falling back to the person's X display.
- Mind View down is a refusal that says so (`failed_launches`), never a fall back to the desktop.
  A failed start is tried again after 30 s.
- `open_app` for a program open on the person's desktop starts nothing (not launched, not raised; the
  mind drives the open window through its surface), except the Browser: a mind's is Mind View's own.
- `open_app` and, for a mind, `files_open` answer after the window is seen: `window: appeared`
  with `where`, or an error that says only what was observed (a refusal; an exit; "no window listed
  within 8 s", which does not say where a slow start may still land). The answer is settled, and
  `open_app`'s also carries `app`: the opened app's own summary (`state`) and its actions with the
  arguments each takes (`actions`, e.g. `new {text?}`, `save_as {path}`), so the next call can act.
- `open_app browser` opens Mind View's browser (its own profile), or is refused, and a mind's
  `browser` tool drives only it. Neither browser has a DevTools port (#1137, #1200): each runs with
  `--remote-debugging-pipe` and the shell hands its stream to the browser service, which picks the
  browser by who calls. The person's Browser (their profile) is theirs alone. The built-in
  companion's own `open_url`, `launch_browser` and `browser_*` tools had no road but that port; they
  say to use the `browser` tool.
- `agent_run` mirrors the command and its output into a terminal in Mind View. The view is text
  and colours only (no screen clears, no carriage returns, no titles), capped per command; the
  answer and the Agents screen keep the full output.
- A person opening an app a mind already has open (dock, tile, `open_app`, a terminal) gets that
  app, not a silent second launch: the second copy asks the running one to `present` itself, and the
  shell brings Mind View forward, because that is where the window is. Every surface on the app
  runtime publishes `present` (`safe`; refused to an agent, since it is the desktop's own handover).
  A copy with no window answers that it has none, and the launch says so.
- `read_mind_view` reads every line of Mind View as text, so an app with content an agent must not
  read masks it when `Boot::for_mind` is set (`yantrik_app::for_mind`). It is set when the launch
  carries `YANTRIK_FOR_MIND` (set on every app started on a mind's display,
  `MindDisplay::mind_view`) or when the window's `WAYLAND_DISPLAY` is not the person's
  (a Mind's display, below), so a launch that lost the marker is still masked. The marker only turns
  masking on. `TestApp::start_for_mind` starts a test that way. There is no literal display name:
  the shell records its own `WAYLAND_DISPLAY` as the person's (`person-display`) and the displays
  Mind View serves (`mind-displays`) in the session's socket directory
  (`yantrik_ipc_contracts::mind_view_displays`). A display Mind View lists is always a Mind's; any
  display but the recorded person's is a Mind's; and if the person's record is lost, a display is a
  Mind's only if Mind View lists it (or the marker says so). A person on `wayland-1` is the person.
  Snippets shows "Code is hidden in this
  window." for its code, searches only titles, tags and language, offers no rail question, and
  refuses editing, Copy, AI Explain and the rail's "What does this do?".
- The Mind desk (#1023, phase 1, `apps/mind-desk`) is one bar along the top of Mind View: a header
  (the Mind's name and state, the tool it is running, Stop… and Open in Agents), a tool strip, and
  a footer (the apps open, how the Mind is housed, the model it says it runs). It is a framework app
  of one window that the shell starts (`mind_view_desk`, on the nested display, not through the
  startup script) and `config/labwc-mind/rc.xml` keeps in a reserved top margin (always on top,
  undecorated, full width at every size, out of
  Alt+Tab, never force-maximised). A Mind acting there can read it and press its buttons, so:
  - the shell answers its three actions to that one process (pid and start time recorded at start;
    no executable path is trusted, since any Mind can run the binary);
  - Stop… stops nothing: `mind_desk_stop` raises a card on the person's desktop, outside Mind View,
    and only the person's Allow runs `stop_agent` (a direct stop would run as the person and let one
    Mind end another's turn). The desk says "Stopped" only when the shell says it stopped the Mind;
  - Open in Agents is held to once in ten seconds and to Mind View being in front;
  - the bar is at the top and not above and below the apps because labwc 0.8 anchors a fixed-height
    window at the top of a display that is resized and not at the bottom; where it really lands is
    measured on pixels by `tests/mind-desk-placement/run.sh`;
  - after a "Keep going" the shell does not put the same stop question in front of the person for two
    minutes (`approvals::DENIAL_QUIET`), and the desk says so;
  - it shows no line a Mind said it is doing (that is withheld from other Minds, and the desk is a
    screen they all read); it returns with per-Mind attribution, phase 4;
  - every string is display-safe by construction (`yantrik_ipc_contracts::mind_desk`), cleaned again
    by the desk;
  - which account a harness runs under comes from the kernel's word at attach, not a name list.
  A copy started anywhere but a Mind's display refuses to run (`App::ON_MINDS_DISPLAY`).
- Not changed by design: `open_app files|settings|launchpad` switches the person's own screen;
  `focus_window`/`close_window` act on the person's windows; a mind typing into the Terminal app
  drives whichever Terminal window is open, including the person's if that is the one open.

### Yantrik's own apps never open in a mind's view (design #978, step 1)

No app of the framework (`frameworks/yantrik-app`) gives a mind a window, whatever order the
launches came in and whether or not the person has the app open. The list of those apps is one
registry in the shell (`yantrik_shell_core::framework`), and each app declares `App::VIEWABLE`
(false for all of them; a guard test reads every app). Everything below is made from it.

- A mind's `open_app` of one, and a mind's `files_open` that would open a file in one, is refused
  before anything is applied, with exactly `<Name> cannot open in your view; use its actions and
  os_describe <surface id> instead.` The browser, `foot` for `agent_run` and the Python apps are
  unchanged. A copy of an app that a mind started itself (a launch carrying `YANTRIK_FOR_MIND`, or
  on a display that is not the person's) never becomes the instance and never hands its launch to
  one: it says the same sentence and ends. A launch handed over from a mind's view applies nothing
  and shows nothing, with files or without.
- `describe shell` → `mind_view.apps_the_person_has_open` says so, generated from the registry.
- **Start on demand.** A `describe` or an `act` on one of these apps that is not running makes the
  shell start its one instance, `act shell start_app name=<id>` (safe; within the reach of a role
  that names the app). The instance starts on the person's display, from the person's session,
  with `--service` and no window: it loads its store and serves intents and `describe`
  (`App::start_service`), and runs nothing the person sees (`App::start`: recovery, dialogs,
  notifications, the Email unsent-draft sentence) until their first window opens. The person's
  launch then presents a native window of the same instance. It ends five minutes after the last
  time an agent used it with no window open, and the person closing their last window does not end it
  while agents are using it.
- An **act waits** for the start, at most 15 s, and then runs exactly once. If the start has not
  finished by then, or failed, the act is dropped, never queued: the answer is `<Name> is starting;
  nothing was done — send it again in a moment.`, or `<Name> could not be started (<why>); nothing was
  done.` A **describe** during the start answers `<Name> is starting; ask again in a moment.`; only a
  failed start says `<Name> is not running: the desktop could not start it (<why>).`
- The shell's `windows`, `launcher.running` and `mind_view.apps` come from what the instances report
  (`<id>.windows` beside the socket), never from launch pids: a windowless instance is not a window.
- **What step 1 does not close.** It decides person against Mind from the asking process's
  environment and display, and (for a launch handed to a running copy) from which program it is:
  only a Yantrik app binary or the shell may hand a launch over. A Mind's `agent_run` that rewrites
  both and runs a Yantrik app binary can still pose as the person. Identity a caller cannot claim
  comes from sessions the shell creates (design #978 section 1), which step 2 builds.
  The display rule has no X11 side either: a process with `DISPLAY=:N` (Mind View's Xwayland) and
  no `WAYLAND_DISPLAY` is "not on Wayland" and counts as the person's. That is a step-2 item too.
- **Left in an agent's start, on purpose.** Email's look at the mail service (it can start the
  service and connect the account, which its intents need), Weather's fetch and its refetch timer
  (they run until the instance goes idle, five minutes after the last use), and Download Manager's
  notifications for a download an agent started.

## The web, for a mind (#2049)

`web_search {words}` and `web_fetch {number or address, from}` are the shell's own actions
(`control_web.rs`), graded `safe` as `send_mail_asked` is, and each raises its own card: the question
on it is `web_search_question` / `web_fetch_question` (`sensitive`, on `ALWAYS_ASKED`, run nothing).
The bridge only passes on: a mind never holds an approval's id and cannot claim that an address came
from a search. The card shows the words whole and quoted and where they go (the Allow is bound to
both: a setting changed while it is up sends nothing). Right before sending and again before
answering: Private mode, Plan mode, a lock, a Stop. Up to three different results of this turn's
last search are read with no card, each asked of the site once (`web_turn.rs`: kept in memory by
the agent as verified, the chat's scope and the turn's number, gone when the turn ends, at a new
chat, a stop, a lock or a new search); anything else asks. One search at a time for the whole desktop,
one card waiting per agent. Each turn leaves one receipt line (`receipts::Web`), written before the
first request leaves: the person reads the words and the addresses, an agent only the counts.

**Where a search goes (#2121).** The person's own SearXNG when it is set. Else the search of a model
account that is shared, is Groq, has its key within reach and has room left today (`web_place.rs`):
the card and the receipt say "Groq, or DuckDuckGo and Google if that fails". Else the browser's engines,
as before. The shell asks; a mind never does. The request is `POST /v1/search` on the gateway, answered
only to the token of the harness `yantrik-shell`, which the shell mints in memory and gives to nobody
(a mind's own token is a 403). It carries the words only: the gateway sends Groq the words, one fixed
instruction and the `browser_search` tool, and reads only `executed_tools[].search_results.results[]`;
the model's own answer is thrown away. Up to ten results (title 120, extract 400 characters, no hidden or
direction signs, no private or local address, each address once) go on in the shape the engines' results
have, as outside text. A spent day, no answer or no results ask the engines, because the card said so.
Round 2: only an account at `https://api.groq.com` is taken, and the card says "Groq" whatever it is
called (`account_search::as_groq`). A mind cannot search through an account by the chat route either:
`/v1/chat/completions` passes only tools of the type `function`, and refuses `web_search_options`,
`plugins`, any setting or model name that searches (`:online`, `compound`, `sonar`, `search`) in one
sentence before any account is asked (`own_search.rs`). After a 429 the account rests for the time Groq
names and the next search goes to the engines at once. The place on the card is read from what was last
found (`gateway/search.rs`), never from the vault on the drawing thread; a worker finds it again. An
account with no room when the card is answered is not a changed setting: the card named the engines too.
A Stop, Plan mode, a lock or Private mode ends the running request at Groq.

Web 3b: the two tools for every mind (`yos-mcp`, `web_search` and `web_fetch`).

- **The bridge passes on only that.** It sends the shell's action the arguments it takes (`words`; `number` or `address` and `from`) and,
  for `web_fetch`, one it alone knows: `carry`, the bytes the way to the mind can carry (`YOS_MCP_CARRY_BYTES`, set by the Mind and
  DeepSeek to what they keep of a result; the bridge's own 24,000 less the fence otherwise). It raises no card and takes no approval id:
  the shell's is the one, also in a conversation that has read private things. Neither is in `mark_act` (the shell marked `outside`
  before the request left; a `read` would make every later command ask).
- **Nothing is lost on the way.** A part is cut in bytes (`page_part.rs`), so text outside ASCII fits too, and the `from` it names is where
  the text the mind got ended. The part is in the fence outside content has (`--- page begins ... ---`, `--- page ends ---`), with a page's
  own line that looks like a fence prefixed.
- **Time.** The shell holds both for as long as a card, the browser's start and the request take, each named once in `web_send.rs`. Every harness's call limit is 300 s (the Mind and DeepSeek 300 s,
  Pi `CALL_TIMEOUT_MS`, Hermes `timeout: 300`), so none gives up first; a test holds each to it. OpenClaw's own tool limit is its
  own setting and was not found here.
- **Steering.** `web_go` to the results page of a known search engine (`search_pages.rs`: one short list) is refused before any card and
  names `web_search`; it goes through, with its usual card, when `web_search` failed in this turn or the person's own words in the turn
  name that site. After the person's no, the answer says to try no other way (not `web_go`, not a command).
- **The others.** A phone's turn: "You can ask for this at the computer." A helper (no turn of the person's open for it): "You cannot
  search the web from here; the person can ask for it in the chat." Another search running: "Another search is running; try again in a minute."
- **Hermes.** Its own `web` and `browser` toolsets stay off (`hermes_config.py check` fails on them, on the platform's list and in
  `delegation.toolsets`), so there is one `web_search` on offer: the desktop's. Hermes's scheduled jobs run on the platform's toolsets,
  which the same check reads; anything its config does not say is Hermes's. OpenClaw has no toolset of this name here; its tool list
  is the bridge's.

Web 2b (the security review of the first cut):

- **Every request counts.** The place among the three free pages is taken under the lock before the request
  leaves (`Turns::claim`) and is never given back: a page that failed (a 404, a timeout, "needs a browser") is
  not asked again without a card, and a fourth page asks whichever three failed.
- **Hermes** calls as `hermes:gateway` while the person's turn is open for `hermes:main`; the shell answers it as
  the chat's mind (`turn_source::calling_attached_mind_in_persons_turn`).
- **Outside text is marked before the request leaves**, for a search and for a page, since even an error carries a
  site's own words. A search that was refused or not allowed marks nothing.
- **The receipt**: a turn's key holds the run of the shell (`agent/run/number`; the number begins again with every
  run), `web_since` reads the files renamed the same day, and each search keeps its own answer ("2 searches, to
  DuckDuckGo. You allowed 1 of the 2 searches.").
- **"Only places I approve"**: the shell reads the proxy's mode from its control socket (`status`, the one
  function `left_today` reads `seen` with, through `egress_line::ask`: 500 ms and 64 KiB for the whole answer, not for
  each read; `seen`, the whole ledger, may be 4 MiB). In that mode, and when the proxy does not answer, every page not yet read asks; a part of a page already
  read (the kept text, looked at before the mode) asks nothing, since nothing is sent for it.
- **The request stops with the person.** `web_send::send` hands the request a "still wanted?" check (a Stop, Private
  mode, Plan mode, a lock, the end of the turn, and a thread that was let go after 45 s all say no). `search` reads it
  before each engine (SearXNG, DuckDuckGo, Google, the plain page) and `yantrik_public_fetch::page_while` before each
  request and each redirect it follows. The companion's own search passes one that always says yes. A request that
  crashes is said to have failed, not to have taken longer than 45 s.
- **The card is the answering agent's.** The shell raises it under `hermes:main`, not `hermes:gateway`
  (`asked_as::answering`, set by the shell's own code for the one call, never by the caller), so a Stop of
  `hermes:main` takes it back and it is not called "Hermes (background)". A limit: a background job of Hermes that asks
  while the chat's turn is open counts as the chat (it did before, too), and its card no longer says "(background)".
- **Every lock forgets**: `session_lock::screen_up` (where Super+L, the menu, the idle lock, sleep and logind end
  up) drops what was kept, and a kept text is not read out through a lock.
- A page read after a card (by its address, or a fourth) is kept like the others, so `from` asks nothing new. An
  address that can never be read (`http`, a private place, sign-in details in it) is refused before a card. A
  request has at most 45 s of its own after the card, so `yos` always hears the true end. A card is not waited for
  once the agent's turn or harness is gone.
- **A phone's turn** is refused outright, before any card, by both actions. The rule said a card for each page;
  the refusal is kept on purpose, since a web card is not put to a person who is away from the desktop.
