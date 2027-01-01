# Attaching a harness

Yantrik OS does not run your agent. It does not hold your endpoint, your model name or your API
key, and it has nowhere to put them. `yantrik-mind` has its own setup, hermes-agent has its own,
OpenClaw has its own — that work is done, and doing it again in this OS would mean doing it worse
and keeping it in sync forever.

Since 6 October 2026 (#673) the OS also *offers* a harness models: the accounts the person added in
Settings, through a local gateway that holds the keys, so a harness never holds one either. Taking
them is the person's choice per harness ("Use Yantrik models"); see
[Yantrik models](#yantrik-models-the-local-model-gateway-and-turn-options).

What the OS owns is **which mind the person is talking to**. This is the interface for becoming
one of the candidates.

## The whole thing

Eight methods on the `harness` socket, all spoken by the harness:

```text
harness.attach   {id, name, detail?, tools?, memory?, conversations?, gateway?}  → {session, as, features?, initiative?, gateway_token?}
harness.poll     {session, feedback_ack?}  → {turn_id, text, context, conversation, agent_token, rekeyed?, origin?, options?} | {}
                                          … either may also carry cancelled: [turn_id], ended: [conversation],
                                            answers: [{turn_id, request_id, answer}], initiative,
                                            notice_feedback: [{seq, notice_id, kind, seen_at, opened_at, at}]
harness.notice   {session, notice}                     → {stored, notice_id, …}  (only when attach said notice_inbox_v1)
harness.detail   {session, detail}                     → {}      (change the line under the name; no re-attach)
harness.chunk    {session, turn_id, delta}             → {}
harness.event    {session, turn_id, event}             → {}      (optional — see below)
harness.complete {session, turn_id}                    → {}
harness.fail     {session, turn_id, error}             → {}
harness.detach   {session}                             → {}
```

Attach, then loop: ask for a turn, stream the answer back in pieces, say you are done.
`crates/yantrik-harness/examples/echo_harness.rs` is a working one end to end, and the only part
a real harness replaces is the function that produces the answer. `harness.event`,
`conversations`, `conversation`, `agent_token`, `cancelled`, `ended`, `answers`, `origin` and `options` are all
optional to use: a harness that knows none of them works exactly as it always did.

A turn may carry `origin`, where the person asked it from (design/channels-2026-09-29.md):
`{"channel": "lens"|"telegram"|"signal"|…, "remote": bool, "person", "carries": ["text","voice","photo"],
"trust": "local"|"e2e"|"provider-readable", "locked": {"open": [thing], "shut": {thing: sentence}}}`. `locked` is there
while the screen is locked: what a turn from a phone may ask about then, and what not, each with the whole
answer to give. It is how it is for this turn; an earlier one may have said otherwise. Absent when the desktop does not say. Use it for register
(terse on a phone) and for what to send back. A turn that is `remote` has a token of its own kind, and
every door holds a call with it to what an app declares a read, whatever the mode, both bypasses
included; everything else is refused (`PHONE:`), with no card. It hands no work to another agent. Only
a mind that runs as its own account and has no shell of its own is sent one (today Yantrik Mind, in a
chat it has for the phone alone, #2211).

What the channel's operator can read goes out only when all of it may. So at the end of a remote turn a
harness tells what the turn read, with one event, `{"kind": "reads", "reads": [{"name", "app"?}]}`: the
names the bridge marks reads with (`calendar.events_between`, `os_describe` with the `app` described).
An empty list says that nothing was read. With no such event, with a name the desktop does not know
as one that may be said, or with a code or a password in the text, the answer stays in the agent's pane
and the phone is told so.

## Why the harness dials in

The OS never connects to you. That is deliberate, and three useful things follow:

- **Anything with a JSON-RPC client can be a harness.** No callback URL, no inbound port, no
  reachability requirement. A harness in a container or behind NAT works like one running beside
  the shell.
- **The OS stores nothing about you.** There is no config file to install and no field anywhere
  for an endpoint or a credential. The protocol has no place to put one, and there is a test that
  fails if a field is ever added.
- **Being attached is what makes you exist.** You appear in the picker when you attach and are
  gone when you stop polling. Nothing to deregister, and nothing can be listed that is not
  actually there.

## …and the one place that rule is wrong

"Being attached is what makes you exist" is right for the *answering* list — you cannot be handed
a turn if you are not there — and it was wrong for **Settings → Minds**, which is the page a
person opens *because* a mind is missing. A harness the image ships but nobody installed, or one
whose unit died with a shell restart, was simply absent from it: no hint that the machine carries
it, that it needs an `npm install`, that it needs a config file, or that a unit merely needs
starting.

So a harness that ships with the image also carries a **manifest** beside its code, and the
Settings list is the manifests rather than the attach registry:

```yaml
# /opt/yantrik/share/harnesses/pi/harness.yaml
id: pi
name: Pi
detail: The pi coding agent, over its RPC mode   # only until it attaches and says better
docs: README.md
unit: yantrik-pi.service                          # omit for a harness something else starts

requires:                                         # missing any → "Not installed"
  - binary: pi                                    # on PATH
    why: Pi itself, which npm installs per user
  - file: yantrik_pi.py                           # beside the manifest, absolute, or ~/…
    why: the harness script

install:                                          # omit and the row names the docs instead
  command: sh {dir}/../lib/install/npm.sh @earendil-works/pi-coding-agent@0.99.1 pi 22.19 --ignore-scripts
  doing: fetching Node from nodejs.org and @earendil-works/pi-coding-agent 0.99.1 from npm

setup:                                            # missing any → "Needs setup"
  - config: pi.json                               # ~/.config/yantrik/pi.json
    why: which provider and model Pi should use
```

From that, `PATH`, the config directory, systemd and the attach registry, each row derives one
state — **Not installed**, **Installing**, **Needs setup**, **Ready to start**, **Starting up**,
**Would not start**, **Attached**, **Answering** — and offers the one thing that moves it on:
*Install* runs `install.command` as a user job with its output streamed into the row, *Start*
does `systemctl --user enable --now <unit>`, and *Use this* appears only once something has
actually attached. The same list is in `describe shell` under `harnesses`, and the same two jobs
are `install_harness` and `start_harness`, both graded `sensitive` because they change the
machine.

An install command has to bring the harness's own program, not assume it: the image ships no
Node, no npm and no Hermes, and every button that assumed one failed on a fresh machine with
"command not found". The installers live in `harnesses/lib/install` — `npm.sh` fetches a pinned,
checksummed Node when there is none new enough and installs a package into `~/.local`, and
`hermes.sh` runs Hermes's own installer — and every one puts its command in `~/.local/bin`. The
page looks there as well as on `PATH`, and each harness's unit puts it on its `PATH`.

Two rules this page keeps:

- **A manifest names a file; it never opens one.** A "Needs setup" row says
  `~/.config/yantrik/deepseek.json` and the name of the variable that holds the key, and that is
  the end of it. Nothing in the catalogue reads a config, so nothing it can print contains a
  credential, and there is a test that writes a key into a fixture and asserts no row carries it.
- **Only attachment makes a mind answerable.** The picker, the quick switcher and `use_harness`
  are unchanged and still work off the attach registry alone. A row on this page saying "Ready to
  start" is a row that cannot be selected, which is the truth.

Nothing about this is required of a harness. A manifest is how something gets *listed before it
runs*; attaching is still the whole protocol, and a harness that just attaches works exactly as
it always did — it appears in both lists the moment it does.

## Driving the desktop

Separate, and it already exists. An attached harness reads and steers the OS through the control
surface every app publishes — `app.describe` and `app.act`, or the `yos` command — which is
graded `safe`/`standard`/`sensitive`/`dangerous` and enforced against your ceiling. See
[app-control.md](app-control.md).

What day it is, is a read. `describe shell` carries `clock` — an object with `date`,
`weekday`, `time`, `utc_offset` and `zone`, like `2026-09-23`, `Wednesday`, `18:31`,
`-05:00`, `America/Chicago` (`zone` is empty on a machine that names none) — and
`describe calendar` carries `today`. A mind that needs the date reads it there rather than
running `date` through `shell.agent_run`: that is graded sensitive, so learning the day
raises an approval card for the person, and the desktop already knows the answer.

Attaching is about the conversation. Driving is about the desktop. Keeping them apart means a
harness can do either without the other: a mind that only talks never needs permissions, and a
script that only acts never needs to attach.

## Agents: conversations, tokens and events

The desktop's **Agents** view (`design/agents-workspace-2026-09-23.md`) shows one pane per
agent, and an agent is **one conversation with one mind**: `<harness>:<conversation>`, like
`pi:c-7f3a91`.

**No shell of its own (`no_shell_of_its_own: true`).** What the desktop heard with no key pressed, and what comes from
the person's phone, goes only to a mind that runs under the mind account (by the kernel's word) and says here that it
acts with the desktop's tools alone: no shell, no program runner and no file tool of its own. Yantrik Mind does. Left
out, it means that the mind has one. Such a turn is refused for any other mind, and for one with a gateway token.

**The gateway token (`gateway: true`).** A harness whose tools bridge is started by the harness's own
runtime, not by the harness (Hermes starts its MCP servers itself, handing them nothing but an
environment), has no way to give that bridge a conversation's `agent_token`, and a mind running as
the mind account (#411) is refused without one. Saying `gateway: true` makes the desktop mint a
second agent for the attach, `<id>:gateway`, and answer its token as `gateway_token`: live for
exactly as long as the attach, held to the harness's reach, taking no turns, never a row in the
Agents view, never stoppable, and never the person's chat, so the Lens's + does not clear its taint.
Its approval cards say "<mind> (background)". The harness hands it to its bridge without an
environment (a pipe, or a socket the bridge asks on: `harnesses/hermes/bridge_token.py`, read by
`yos-mcp` into memory; a bridge handed it by pipe is then non-dumpable, one that asks a socket is not). Never for a shared attach, and a
`resume` cannot claim the name.

**Conversations.** A harness that can hold more than one conversation at a time — a process per
conversation, a history per conversation — says `conversations: true` when it attaches. The
desktop then issues conversation ids itself (`c-` and six random hex digits, never issued twice,
so an id from an earlier session cannot name a live agent), and every turn names its
`conversation`. A harness that does not say so has the one agent `<id>:main` and gets every turn
in `main`; the Agents view says "holds one conversation at a time" rather than pretending
otherwise. The Lens always talks to the answering mind's `main`. The desktop runs at most six
live agents at once, across every mind, and says so when asked for a seventh.

**One turn at a time per conversation, first in first out.** The desktop hands a conversation its
next turn only once the one in flight is completed or failed; different conversations run at
once. `/stop` alone does not wait, because it is how a person interrupts the turn that is
running. (Turns used to be handed out newest first; they are not any more.)

**Agent tokens.** Every turn carries `agent_token`: 128 random bits as hex, minted when the agent
was created and the same for every turn of that conversation that is asked in the same way. A turn
asked in another way than the one before (spoken with no key held after typed, say) carries a new
token and `"rekeyed": true`: give it to the tools you start from here on, and let what runs under
the old one finish there. The desktop judges each act by the token it came with, or by a
stricter request that came since, so an old token is never a looser one to keep. Pass the token to the tools you start for
that conversation as `YANTRIK_AGENT_TOKEN` — the `yos-mcp` bridge a conversation uses — and to
nothing else: not the model, not a log. The shell resolves a token back to its agent, and checks
the caller descends from the process that attached (the kernel's `SO_PEERCRED` at `attach`), so an
act can be recorded against the agent that asked. The limit is stated in the design: processes of
the same user can read each other's environment, so this stops confusion and casual
impersonation, not a hostile program running as the person.

A harness that attached without a pid the kernel could report (the TCP dev path) vouches for
nobody: every call carrying one of its tokens is refused, and the refusal says why.

**What the bridge does with it.** A `yos-mcp` started with `YANTRIK_AGENT_TOKEN`:

- carries it on every act, beside the arguments — through `yos`'s environment, which `yos` sends
  as the top-level `agent_token` of `app.act`. Never on a command line (any user can read another
  process's), never among the arguments, and so never on an approval card or in
  `mind-audit.jsonl`; an `agent_token` a model puts into `args` is dropped, and nothing the bridge
  returns or logs repeats the token;
- runs `os_act terminal.run {command}` as `shell.agent_run {command}` instead: the command gets a
  terminal of the agent's own in its pane, the person's Terminal is not opened, typed into or
  raised, and the answer carries the exit code.

It also offers the agent's terminal as tools of their own, listed only with a token:

| tool | runs | grade |
|---|---|---|
| `run_command {command, cwd?, wait_seconds?}` | `shell.agent_run` | sensitive: a card in `ask` mode |
| `command_status {job, wait_seconds?}` | `shell.agent_job` | standard |
| `command_input {job, text}` | `shell.agent_input` | sensitive |
| `command_kill {job}` | `shell.agent_kill` | standard |

`run_command` answers when the command has ended — exit code, the directory it ended in, the end
of its output — or, still going after `wait_seconds` (120 by default, at most 600), with a `job`
id. Each answer also carries the shell's own account under `_meta` (`yantrik/command`), for a
client that wants the exit code as a number. A call that waits for a command can take as long as
its wait on top of an `os_act`'s own budget, so a client allows `wait_seconds` more than its
usual timeout (`mcp_timeout` in the Python library does, and so does pi's extension).

And it offers the ways to hand work to another agent — also only with a token:

| tool | runs | grade |
|---|---|---|
| `new_agent {mind, task}` | `shell.new_agent` | sensitive: a card in `ask` mode, in the asking agent's pane |
| `send_to_agent {agent, text}` | `shell.send_to_agent` | standard |
| `stop_agent {agent}` | `shell.stop_agent` | standard |
| `read_agent {agent, last?}` | `shell.read_agent` | safe |

`new_agent` answers at once with the new agent's id (`pi:c-1a2b3c`); its row on the Agents screen
says who started it. The shell holds the caller to its token, never to an argument: an agent
another agent started cannot start agents of its own, one agent holds at most three running at
once, the desktop's cap of six still applies, and an agent may send to, stop and read only the
agents it started (and read itself). A child starts with nothing of its parent's — its first turn
is its task and the desktop's context, with a token of its own, and a grant asked for one agent
is not spent by another through `consume_approval`. Stop on a parent stops its children.
`read_agent` answers with the agent's recent turns as text, and counts as reading private state
for the bridge's taint rule: after it, the bridge will not type into a page, and an address it has
not been to is the person's to allow (a card showing the exact address). What counts as a private
read, for `os_describe` and `os_apps`, is in `docs/app-control.md` ("What reading an app taints").

**Two marks (#2049).** A conversation holds `read` (private state: it makes commands, hand-offs and
addresses ask) and `outside` (text taken in from outside: it makes an own correction ask, and nothing
else). Every read the bridge marks keeps its `read` and adds the same name to `outside` (`taint_mark`'s
second argument), but for the calendar's own marks, which an own correction forgives; a page in the
browser may be the person's webmail, so it never moves from `read` to `outside` alone. A mark that
cannot be written counts as outside text. A hand-over (`new_agent`, `send_to_agent`, `hand_off`, and
another mind chosen in the same chat) copies both marks from the sender to the receiver before its
first word, and `read_agent` or a `hand_off` that waited brings the receiver's back with the answer.
What a search numbered, the pages kept, the free pages and an Allow never travel. A bridge that the
desktop does not follow (no token) keeps its own list as before: `correction_tainted` asks for the
desktop's `outside` and, beside it, for what the bridge has marked, so nothing asks less than it did.

What a hand-over carries, path by path, and what it does not (#2049, web 3a, round 2):

- *Another mind in the same chat.* The marks are copied where the hand-over's text is built (`wire/chat.rs`), at that moment, and not
  where the mind is chosen: a mind that was still at work reads on in between, and its marks are in the copy.
- *A recipe the person started.* It has no sender, so the run has a record of its own: every agent of the run takes the run's marks
  before its first word and gives its own back, so the next step has what the first read; an agent that **fails** gives its marks
  back with its reason, as one that answers does. A run that an agent asked for starts from that agent's marks. Another run never hears
  them. The shell keeps that record in memory, and a run goes on after the shell restarts, so the run keeps the marks too, in its own
  saved variables (`_marks`: names of the marks only, no text), one record for each run (a recipe run again is a run of its own, so the
  marks of old runs do not pile up in the next one). The shell puts them back before the next agent's first word. A saved run that has
  agents in it and no such field was saved before the field was kept: it is read as marked (the name `an earlier run`). The limit: what
  an agent read between the clock's last look at it and a restart is not in the saved run.
- *Hermes as a helper.* Its one bridge calls as `hermes:gateway` for every turn, so a call cannot be matched to a helper by its token.
  The shell places the call by the host's rows: a turn of `hermes:main` that is open (in the person's chat the call is the chat's), and
  when none is, the helpers' own rows (main idle, a helper at work: the call has a turn of its own, named by the helpers at work). In
  either case the marks of **all** of that harness's helpers with a turn open are told to it together (in the person's chat too), and
  what it marks goes back to all of them. A helper that is not at work is told nothing. The limit: with two helpers at work at once, each
  is told what the other read, and a chat with a helper at work beside it shares its marks with the helper.
- *A mark that could not be written* is known to the bridge alone. The call that hands over (`new_agent`, `send_to_agent`, `hand_off`)
  carries the names of those marks in its own arguments (`marks_lost`, set by the bridge and never by a mind), and the shell takes them
  before the receiver's first word. Nothing is asked of the shell first and nothing waits, so a shell that answers the mark too late holds
  the hand-over up not at all. The limit: `send_message` (the Lens, as if typed) and another mind chosen in the same chat do not carry
  `marks_lost`: they copy what the shell holds; the bridge's own count of a lost mark still makes its own corrections ask.

What is **not** carried, by name:

- *A tokenless bridge* (Hermes's and OpenClaw's own, as a sender): the shell keeps no record for it and copies nothing from it. Its own
  flag is all there is, as before. What it is *given* reaches it only through the turn it answers (above).
- *The built-in companion* has no believed token, so nothing is copied from it, and nothing reads what is copied to it. Its rules
  (`taint.rs`) hold what its turn read on the thread of that turn, and a hand-over reaches the shell on another thread through the
  control surface, where that record cannot be read. Plumbing it across is more than a few lines, so it is a limit, not a half-measure.
  The companion's own recipe steps (its own tools and its own turns, not an Agent step, which goes through `hand_off`) belong to this
  limit: what such a step read is not a run's mark.

The taint lasts for the person's conversation, as the desktop counts it, not for the bridge
process. The bridge reads which conversation it is in from the shell (`taint_scope`) and marks
each private read to it (`taint_mark`); neither takes anything from the mind. Only a bridge the
shell attributes to the Lens conversation follows it, and that means a believed token for
`<harness>:main`. Every other bridge keeps its own taint for as long as it runs, as the process
scope did: another agent's bridge, and every bridge with **no token**. A tokenless bridge
(Hermes's, OpenClaw's) is the gateway's. It serves the gateway's cron jobs, background tasks and
other platforms as well as the Lens, and the shell cannot tell which of them a call came from. So
the person's **+** does not clear it, and its refusals say so. Only the person's **+** in the Lens
begins a clean conversation: not `new_chat` on the control surface, not a typed `/new`, not a
restart of the desktop, the harness or the bridge. A scope read back from disk is reported
`begun: start`, so a record that says otherwise clears nothing. A shell that cannot answer leaves
the bridge in the same, tainted conversation.

And one more, for handing work to a role from the desktop's **agent catalog** rather than to a
mind (design/desk-and-mind-2026-09-23.md, section 5):

| tool | runs | grade |
|---|---|---|
| `hand_off {role, task, context?, wait_seconds?}` | `shell.hand_off` | sensitive, as `new_agent` |

A role — Researcher, Planner, Coder, Reviewer, Red team, Writer, Chair, Scribe, or one of the
person's own in `~/.config/yantrik/agents/*.toml` — names the minds that run it, best first; the
shell starts it on the first one attached that holds a conversation per agent, with the role's
standing instructions, the task and the context as its first turn. `describe shell` lists the roles
under `catalog`. The same rules as `new_agent` apply, and the role's **reach** caps it further: its
agent is held to the role's surfaces and grade ceiling on every door that carries its token, and
anything else is refused with `REACH:` (the bridge relays that as a policy answer, and never puts a
question outside the reach to the person) — except that the role may open an app its reach names:
`shell.open_app` with its name is within the reach, whatever the ceiling, because a closed app
cannot be read and opening a window is not an act on its data. With `wait_seconds` the call waits for the role's
answer and hands it back — which counts as reading private state — so a client allows
`wait_seconds` more, as for `run_command`.

### Formations

A **formation** is a recipe whose steps are catalog roles (design/desk-and-mind-2026-09-23.md,
section 6): an `Agent {role, prompt, store_as, context?}` step hands a turn to a role through the
same `hand_off`, and keeps its answer for the steps after it. Agent steps that do not read each
other's answers work at the same time — at most three at once; a fourth waits for a place — and a
step that reads an answer waits for it, without holding up the companion's worker. Four ship as
built-ins: **Council** (three seats answer one question at once, the Chair weighs them), **Red
team** (author, attacker, two rounds), **Build** (Planner → Coder → Reviewer, the findings back to
the Coder once) and **Writers' room** (three writers, one voice each, the Scribe assembles).
`describe shell` → `recipes` → `formations` lists them with their inputs.

A mind starts one with `os_act shell run_recipe {recipe, inputs}` — **sensitive**, so in `ask`
mode the person sees the card first — and the person with Start on the Recipes screen. Either is
the run's leave for its agents, and it records the digest of each role's definition as it is at
that moment: a role whose definition changes before its step (a file in `~/.config/yantrik/agents`
replacing it, with another mind, brief or reach), or one the run names only later, is refused with
a sentence, never run. The companion's own `run_recipe` tool, graded standard, refuses a
formation. A run nobody started at the desk (a trigger or a timer, once #187 wires them) asks the
person on a card naming the recipe and the role before any role above `safe`; denied or left to
expire, the step fails.

The hand-off is from the recipe: each agent's row and its approval cards say "Council recipe →
Reviewer", and every start without a card of its own is written to the record of unasked actions
under the recipe's name. It is held to its role's reach, and it is a child — an agent a recipe
started cannot start agents of its own; an agent another agent or a recipe started cannot start a
formation. No place under the desktop's cap of six, or under the asking agent's three, queues the
start rather than racing the person's own: the recipe waits at the step, **needs you** on the
Recipes screen and in the mind panel with the reason, for at most 30 minutes, then fails saying
what it waited for. An agent waiting on the person in its own pane makes its recipe need them too;
a card of its that expires unanswered, or that the person denies, fails the step — never "done"
with whatever it said after. An agent that fails, runs past its role's minutes, or is gone after a
restart fails the recipe with the reason; one that answered before a restart is heard from its
saved session. `cancel_recipe` lets its agents go.

An approval a call with a token asks for is drawn in that agent's pane as well as in the Lens —
the same card under the same request id, so answering either answers both — and the card names
the agent. A token that does not check out puts the card in no pane and says so on it.

Without a token, the bridge behaves exactly as it did.

**Notes for the next turn.** A command still running when its call returned (`running: true`)
that finishes later is reported to its agent at the start of its next turn: the turn's `context`
carries `"notes": ["Your command `make` (job …) finished after the call that started it had
returned: exit code 0, after 2m 14s, in /home/me/proj. Its last lines: …"]`. A note is
delivered once, an agent holds at most eight, and they end with the agent. Not on `/stop` or
`/new`, which the harness answers itself; the turn after carries them. A harness whose model sees
nothing else of the context should show it these: `turn.notes_before(turn.text)` puts them in
front of the person's message, which is what pi does.

**Stopping.** When the person stops an agent, the turns waiting for it are failed, the one in
flight is settled for the reader at once, and the harness is told on its next poll:
`cancelled: [turn_id]` (stop working on it) and, for a harness with conversations,
`ended: [conversation]` (let go of its process and history). A harness that is mid-turn and only
sending learns the same from the answer to its chunk, `{"dropped": true}`; one that polls while it
works (Hermes does) hears it within a poll. Either way the desktop has only *told* the harness:
nothing in the protocol stops the agent. The harness interrupts the run with its own stop and lets
go of anything the run is waiting on (a question it asked), so the next message is an ordinary
turn. Hermes does this in `harnesses/hermes/stop.py`: the pending clarify is cleared, its `/stop`
is sent and waited for, and the turn is closed only once `/stop` has returned; a `/stop` that
failed or did not return closes the turn saying Hermes did not stop. A harness that cannot be
told, or does not act, is not claimed to have stopped: the desktop only says it stopped waiting.
Whatever the harness still sends for a cancelled turn is answered `{"dropped": true}`, and closing
it is accepted. A harness that attaches again — it restarted, or the desktop did — gets new
agents; the old conversations and their tokens are gone.

**Runs and questions (#25).** Every turn a harness takes is kept as a *run*: its state and a
sequenced log of what it streamed, written before the call that sent it is answered, in
`$XDG_DATA_HOME/yantrik/runs.db`. A run ends `done`, `failed` (with why), `cancelled` (the person
stopped it) or `orphaned` (its harness detached, went quiet or restarted, or the desktop did);
an orphaned run stays readable and is never resumed. Run ids are turn ids, and never repeat.

To ask the person something and wait, send a `request` event with your own `request_id` (unique
within the run). The answer arrives once, on a later poll, as
`answers: [{"turn_id", "request_id", "answer"}]`, and only to the connection answering that run
(one replaced by a re-attach gets nothing). The desktop refuses, with the reason, a second answer
to the same request, an answer to a question the run never asked, and one after the run ended —
so an answer meant for one question can never release the next. Only this answer counts: the
person saying "yes" in the chat is conversation, not an answer. In `harnesses/lib`,
`turn.ask(prompt, options, timeout=…)` does all of this and returns the answer, or `None` when
there is none to wait for (the desktop did not take it, the turn was stopped, it timed out).
A desktop that keeps no runs
refuses a `request` rather than leave it unanswerable.

In the Lens, a question from the mind the person is talking to is drawn in that reply, where it
was asked, and while it waits the composer answers it: what the person types and sends is
delivered as this answer, the same way a typed answer in the card is (`by_option` false, so a typed
"Erase" is still not a pressed one). A harness needs nothing for this; it gets the answer on a poll
as it would from the card.

**Events.** Text still travels as `harness.chunk`. Beside it, `harness.event` says what the agent
is *doing*, and the Agents view draws each tool call as a card:

| `kind` | carries | shown as |
|---|---|---|
| `tool_start` | `call`, `name`, `target`, `args` | a card opens, running |
| `tool_output` | `call`, `stream` (`stdout`/`stderr`/`terminal`), `delta` | text inside that card |
| `tool_end` | `call`, `ok`, `summary`, `exit_code?` | the card settles ✓ / ✗ |
| `thinking` | `delta` | a folded "thinking" line |
| `status` | `text` | the agent's state line |
| `reads` | `reads`: `[{name, app?}]` | nothing; what a turn from a phone read (`origin`, above) |
| `usage` | `model`, `input_tokens?`, `output_tokens?`, `cost_usd?` | the details panel; they add up |
| `request` | `request_id`, `prompt`, `options?`, `recommended?` | the agent waits for you, asking `prompt`; `recommended` (an index into `options`) is marked on the card, never chosen for you |
| `redact` | `request_id`, `needles: [{sha256, len}]` | nothing: the shell erases its copies of the words (below) |

`call` is your own id for the call (pi's `toolCallId`, an OpenAI `tool_call.id`), unique within
the turn. The types are `crates/yantrik-harness/src/event.rs`. The desktop enforces a lifecycle,
and a refusal is an answer (`{"refused": why}`), never an error — an event that could not be shown
is not a reason to lose the turn:

- an event is accepted only for a turn in flight, from the session that holds it;
- a call's events come in order: `tool_start`, its output, one `tool_end`;
- `complete` and `fail` are the end: events after them are dropped and counted, and a call still
  open is settled for the reader as *interrupted* — as it is when a harness detaches, restarts,
  goes quiet or is stopped;
- one event is at most 64 KiB as JSON; send a long output as several `tool_output` events;
- an event of a kind the desktop does not know is ignored (`{"ignored": …}`) — a newer harness
  must not break an older desktop — and a malformed one of a kind it knows is logged and counted.

**Forgetting: `redact`.** When the person asks a mind to forget something, the mind asks a
Keep/Erase question (a `request` with `options: ["Keep", "Erase"]`) that **contains each text it
will erase inside double quotes** — `Forget “Priya lives at 12 Elm Street”?` — and, on *Erase*,
erases its own memory. The shell keeps copies of its own — the agent's pane transcript
(`~/.local/share/yantrik/agents/<agent>.jsonl`) and the run store (`runs.db`, its WAL included) —
and `redact` is how the mind asks for those to go too, without the words ever travelling:

```json
{"kind": "redact", "request_id": "forget-1",
 "needles": [{"sha256": "<64 lowercase hex>", "len": 5}]}
```

Each needle is the SHA-256, as UTF-8, of the words' **canonical form**: NFC first, then Unicode
default lowercasing (Rust `str::to_lowercase`; Python `unicodedata.normalize('NFC', t).lower()`).
`len` is the canonical form's length in Unicode scalar values, counted *after* lowercasing, which
can change it ('İ' U+0130 lowercases to 'i' + U+0307, two scalars). At most 16 needles; each
`sha256` is 64 lowercase hex digits and each `len` 4 to 4096 (a shorter one is refused: `"a needle
is too short to erase safely"`). The shell puts each text it holds in
the same canonical form and slides a window of `len` scalar values over it, hashing each window.
So matching is case-insensitive and over NFC: one needle for "priya" erases "Priya", "PRIYA" and
"priya", composed and decomposed "é" (or "É") are the same, and a harness sends each text once —
never its case variants. Nothing else is folded ("ß" is not "ss").

What is replaced is the **original** stored text: each canonical scalar knows the bytes it came
from, and a match replaces the stored span that produced it. Where a window begins or ends inside
what one stored character became (the "i" of a lowercased "İ", an "é" stored as "e" + U+0301), the
span widens to that whole character. Text around a match keeps its own case and normalisation.
A reply arrives in chunks, and the chunks are **joined before matching**: a name split across two
chunks, or around a tool card, is still found.

The host applies it only when all of these hold, and otherwise answers `{"refused": why}` and
changes nothing:

- **(a)** `request_id` is a question *this* run asked — send it on the turn that asked;
- **(b)** the person's stored answer to it is exactly `Erase`, `Erase` was one of the question's
  options, and the person **pressed** it: a typed "erase", "Erase" typed into the answer field, or
  "Erase" as a free answer is not;
- **(c)** the run is in flight, or ended no more than five minutes ago — so it may follow
  `complete`;
- **(d)** it comes from the harness and session that hold the run;
- **(e)** every needle **equals one whole quoted span** of that question, as the person was
  **shown** it when they answered (`{"refused": "a needle is not in the question the person
  answered"}` otherwise). A quoted span is the text between a pair of double quotes in the shown
  prompt — its first 2000 characters, or the 1999 before the card's ellipsis when it is longer —
  in canonical form, at least 4 scalars long:
  - only double quotes delimit. Single quotes, apostrophes, `‘` and `’` never open or close a
    span, so `"don't share 'x'"` is one span;
  - a straight `"` (U+0022) **opens** only at the start of the text, or right after whitespace or
    one of `(` `[` `{`; it closes at the **next** `"`, and only if that one is followed by
    whitespace, one of `.` `,` `;` `:` `!` `?` `)` `]` `}`, or the end of the shown prompt. Inside
    `"…"`, `“` and `”` are ordinary characters;
  - `“` (U+201C) opens and `”` (U+201D) closes, at the next `”`; curly quotes used backwards,
    `”…“`, are never a span. Inside `“…”`, `"` is ordinary;
  - a span whose text **starts or ends with whitespace** is no span;
  - left to right; spans do not nest; no escapes; wherever an opener makes no span (no closer, a
    closer in the wrong place, or the whitespace rule), the scan goes on from the character after
    it. Whitespace is Unicode `White_Space`.

  So `Forget 27" don't touch ~/Photos "Priya"?` quotes only `Priya`; `Forget ”Priya“ and ”x“`
  quotes nothing; `Forget ""Priya" do not delete "Elm"` quotes only `Elm` (which, at three
  scalars, is too short to erase).

  So each needle is exactly one quoted span: not a piece of one ("not" out of “you will not delete
  ~/Photos”), not words outside the quotes. The spans are taken when the answer is recorded and
  kept as digests (`requests.quoted`), so a later erasure that rewrites the prompt cannot make new
  quoted words. In Python, `quoted_spans(question)` in `harnesses/lib` follows the same rule; both
  sides are held to `harnesses/tests/fixtures/redact_spans.json`.

  **The card shows what Erase removes.** On a Keep/Erase question (one of its answers is exactly
  `Erase`), the question card — in the Agents pane and in the Lens — draws, under the mind's words
  and set apart from them, a line the **shell** makes from those same quoted spans: `Erase
  removes:` and then **every** span of at least 4 scalars, each on its own line in `“…”` (control
  and bidi characters drawn as escapes); or `Erase removes nothing from this conversation` when
  there are none. A list taller than the card allows scrolls, and the card's Erase button stays
  disabled — "Scroll to the end of the list to erase." — until the list fits or has been scrolled
  to its end. Whatever the quote marks look like, the person sees every span a `redact` may carry
  before pressing Erase.

One `redact` per question; a second is refused. Accepted, the reply is
`{"redacted": <places>, "where": ["transcript", "runs"]}` (and `"masked": n` when records were
masked, below). If the erasure committed but the run store could not put `secure_delete` back
afterwards, it still happened, and the reply says so: `"warning": "secure_delete could not be
restored on this connection"` beside `redacted` and `where`.

A needle is only a digest, so the shell has to hash every window of every needle length in full.
That is bounded at 2^30 bytes hashed (each window's, plus 64 for the hash's last block), across
the run store and the transcript together, and checked **before anything is copied**: from the
raw lengths of the texts alone (their bytes × the sum of each distinct needle length plus 64),
then again, exactly, on the copies. Over it, the whole `redact` is refused with `"too much to
search; ask again with fewer or shorter needles"`, before anything is searched or changed, and the
question is not used up — send it again with fewer or shorter needles. The third such refusal for
one question uses it up (`"too much to search, three times; this question can no longer be used
to erase anything"`), and its record says "Not erased (too much to search)." The texts are copied out under each store's lock and searched with no lock
held; each match is checked again against the text as it is when it is applied, and skipped if it
no longer hashes to its needle.

What it erases is the question's own conversation: in the run store, every run of that agent held
by the **same session** as the run that asked; in the pane, the agent's session. There, the
person's prompts (and the prompt a resumed run carried over), the agent's reply text, thinking and
`status` lines, the questions it asked — **the Keep/Erase question's own prompt included**, since
it quotes the words, in the run store's `requests` row and `request` event, the pane's question
card and the saved session —, the shell's notes, and the agent's title and status are each
replaced with `[erased at your request]`, and counted in `redacted`. What it does **not** erase is
the record of what happened: tool calls, approvals, the refusal lines, the mind audit, answers and
options, states, sequence numbers and times. A harness cannot use `redact` to make an action
disappear, nor hide one: an approval is shown exactly as it was (its `app.action` and how it came
out), and a tool call keeps its name, its target and its arguments in view. Only a tool call's
**free text** — its preview, its summary, the strings under its free-text arguments (`text`,
`content`, `body`, `message`, `note`, `title`, `subject`, `prompt`, `query`, `description`,
`summary`, `comment`, `reply`, `answer`; none for a command, whose arguments — text typed into a
terminal, a query, an instruction handed on — are the action itself) and its output when that is
no longer than 64 KiB — is
*shown* masked when it holds the words: the pane, `read_agent` and `describe shell` draw it with
the marker, keyed by the erasure, and the call itself keeps them. In the pane, and only there, the
person can press "Show what was erased here" on a masked card to see it as it was; nothing a mind
can read draws it unmasked. Each erasure is recorded as the question, how many places and when —
no words and no digest — and the pane and `describe shell` (`erased`) say "Erased N places at your
request." The `redact` itself is never logged, kept in the run log or passed to a reader.

On disk: the run store turns on `secure_delete` for the update, commits it in one transaction, then
runs `wal_checkpoint(TRUNCATE)`, so the old page images leave `runs.db-wal`; the session file is
written beside, flushed, renamed over and the directory flushed. Neither reaches below the file
system — its journal, blocks a truncated file gave back, snapshots and backups may still hold the
old bytes — nor copies the shell does not keep for the agent. A question's words are never put
in a notification, a Lens bubble the shell restores, or the sentence a mind's progress is told in
(which also goes to another mind in a handover): they say only that it is asking you something.

In `harnesses/lib`, `turn.redact(request_id, texts)` hashes each text locally (`needle(text)`, the
canonical form above) and sends only the needles; it returns the desktop's reply. The digests and
lengths both sides must compute for a few hard cases ("Straße", "İstanbul", "É" composed and
decomposed) are in `harnesses/tests/fixtures/redact_needles.json`, asserted by the Rust and the
Python tests alike.

**Events are the harness's claims.** The pane marks cards from events as *reported*, apart from
what the shell verified itself. Keep writing the trail line (`⚙️ …`, below) into the text as
well: every panel that draws no cards, and every reader of the transcript, still sees the call.

**In Python** (`harnesses/lib/yantrik_harness.py`), a `Turn` has all of it:

```python
turn.conversation, turn.agent_token            # which agent this turn is for
turn.rekeyed                                   # the token is new for the same conversation
turn.notes, turn.notes_before(turn.text)        # what the desktop has to tell it since its last turn
turn.tool_start(call, name, target="", args={}) # also writes the trail line (trail=False not to)
turn.tool_output(call, delta, stream="stdout")  # cut into pieces under 64 KiB for you
turn.tool_end(call, ok, summary="", exit_code=None)
turn.thinking(delta); turn.status(text)
turn.usage(model="", input_tokens=None, output_tokens=None, cost_usd=None)
turn.ask(prompt, options, request_id=None, timeout=None)   # the person's answer, once
turn.redact(request_id, texts)                  # after an Erase answer: digests only, never the texts
```

and a mind that holds one conversation holds many by being made once per conversation:

```python
Harness("pi", "Pi", PerConversation(lambda conversation, token: PiMind(config, token=token)))
```

`PerConversation` announces `conversations`, makes a handler when a conversation's first turn
arrives, closes it (`close()`) when the desktop ends that conversation or a turn arrives under a
new token, and keeps the record of the chat for the one made after it. When the turn is `rekeyed`, a
handler with `take_token(token)` is given the new token instead and keeps its history. It also keeps `concurrent = False` per conversation: a second message to the same
conversation still gets "still working on the previous request", while different conversations
run at once. `/stop` and `/new` act on their own conversation only. Against a desktop too old for
`harness.event`, the events are skipped after one log line and the trail lines carry on.

## Yantrik models: the local model gateway and turn options

*6 October 2026, #673.* This revises the rule this page opens with, that a harness brings its own
models. It still may — and one that opts out keeps its own setup, shown in the picker as "uses its
own models" — but the OS now also offers every mind the accounts the person added once in
**Settings → AI & Intelligence**, through one endpoint it owns. Keys never reach a harness.

**The gateway.** `http://127.0.0.1:7460/v1`, on loopback only (`crates/yantrik-gateway`):

```text
GET  /v1/models              → {"object":"list","data":[{"id":"<account>/<model>","owned_by":"<account>",
                                 "yantrik":{"name","efforts":["easy","medium","high"],"vision","context","tools"}}]}
POST /v1/chat/completions    → OpenAI chat completions; "stream": true streams server-sent events
     Authorization: Bearer ygw-<64 hex>      the token the OS gave this harness, nothing else
     {"model": "<account>/<model>", "effort": "easy|medium|high|xhigh", "messages": [...], ...}
```

- **The model id is `<account>/<model>`**: the account as Settings names it (`ollama-cloud`,
  `free-groq`), a slash, and the provider's own model id, which may hold slashes of its own
  (`free-groq/openai/gpt-oss-120b`). `/v1/models` lists what this harness may use.
- **`"model": "picked"`** is whichever model the person picked for this harness in the ask bar,
  resolved at each call. "Use Yantrik models" writes `picked` into a harness's config, so a pick
  takes effect on its next call without its config being written again or it restarting; one
  that reads the turn's `options.model` may send that instead. `/v1/models` lists `picked` first,
  with what it is now under `yantrik.picked`.
- **`effort`** (or OpenAI's `reasoning_effort`, in any of its words) is turned into the provider's
  own knob: Ollama's `think`, OpenAI's and Gemini's `reasoning_effort`, OpenRouter's
  `reasoning.effort`, Anthropic's thinking budget. A model with no knob is sent none. A level the
  model does not have becomes the nearest one below it. A request that names none is given the
  effort the person picked for that harness, so one that never reads `options` still thinks as
  hard as was picked.
- **The token is the harness's own.** A harness is wired when it is installed (by the ISO, the
  installer or Settings → Minds → Install), with no question: a token is minted and written
  into that harness's own config, the harness's way, with `picked` as its model, and its own file
  kept for Revert. The installers' step is `yantrik-ui --wire-model <harness>` (idempotent, no
  TTY; `wire_model` in harnesses/lib/install/common.sh). "Use its own models" on the row puts the
  file back and keeps later installs from wiring it; "Use Yantrik models" wires it again. A wrong
  or missing token is a 401. A request carrying an `Origin` header (a web page) is refused.
- **Private context goes where the person chose.** Every mind has YantrikDB memory, so every token
  is marked as carrying private context. Per account the person chose (Settings → AI accounts):
  **Share** ("Share what your minds know about you with <provider>") sends the call unchanged;
  **Private lane** ("Keep personal things on this computer") sends it to the local model kept as
  the private lane, and the call log records which model answered (`lane_for` names the one the
  call asked for); **Off** ("Don't share") refuses it with 403 `private_context_not_shared` and the
  fix: "Set up a private lane, or allow sharing with <provider> in AI accounts". An account on this
  machine or network is always Share. Private mode stops all gateway calls, including local ones, and blocks new calls until it ends.
- **Stop and parallel turns.** The host can cut a specific model connection when the harness has
  one active turn or the user's text identifies a single turn. If several helpers share the same
  brief or none matches, the call proceeds under the same harness checks. Stop ends the selected
  turn at the host. Its unattributed provider connection can keep running because cutting it could
  interrupt another helper. Private still cuts every connection. A connection without a unique
  turn cannot supply a per-turn Hermes delivery receipt.
  A known interruption appears in the transcript and the person's latest-turn status as
  “Reply interrupted. Check the answer before using it.”
- **A cut or quiet answer** (#1888, Pi and Hermes). The gateway marks why each stream ended
  (`outcome`: empty for finished, `upstream_cut_off`, `quiet_ended`, `harness_left`). A stream that
  stops without its own end is never passed on as a bare end (Pi retries by itself, Hermes continues
  and joins old text to new): the harness gets one error event ("Connection lost: the answer was cut
  off."). After text or a tool call the turn is marked cut, its later main requests end at once, the
  half answer stays, and the host offers Try again (a new attempt from the person's message, as for a
  harness that died before any action) unless the run acted. Before any text, the harness's first
  retry goes through and a further drop is held for the person as a refused call is. After 45 s without
  an answer byte (60 s before the first, 180 s for a local model; keep-alives, empty chunks and error
  events do not count, thinking does) the turn's line says "No reply for N seconds." with Stop and Try
  again. Nothing is cut by itself, and nothing is sent after Stop or Private.
  Which request is the turn's own is said by Hermes, not guessed from its text: the plugin's `llm_request`
  middleware adds `X-Yantrik-Run: <turn>.<attempt>` (`<turn>` alone from a desktop without attempts) for
  the agent's own turn loop (a sub-agent has another session and gets none). Only Hermes's is read:
  digits only, bounded, anything else is no label, and from another harness the header is ignored. The
  gateway believes it only for a run in flight under, or cut for, the harness whose token made the call;
  it grants nothing, is not sent to the provider and is not logged. A cut remembers the attempt in the
  label of the call that was cut: a labelled request of that turn with the same or a lower attempt is
  refused, also after the new attempt was claimed; a higher one is the new attempt's and passes, while a late
  request of the old one stays refused.
  Labels are compared with labels only, never with a lease's generation. A request without a label is a
  helper's only for a run that has already sent a labelled one (no clock); otherwise the person's words
  (the message's end) decide, as for Pi. A tool result marks a run as acted only for the run's own request.
- **Every call is logged without content**: harness, account, model, effort, status, tokens, time
  (`~/.local/state/yantrik/gateway-calls.jsonl`). The status shown for a mind comes from these.

**Turn options.** A turn may carry `options` — what the person chose in the picker above the ask bar:

```json
"options": {
  "model": "ollama-cloud/deepseek-v4.1-flash",
  "effort": "high",
  "attachments": [{"name": "plan.md", "path": "/home/p/plan.md", "mime": "text/markdown",
                   "size": 1834, "sha256": "…", "handed_over_by": "person", "via": "lens",
                   "at": "2026-10-06T10:00:00Z", "content_b64": "…"}]
}
```

Every field is optional and absent when not chosen; a harness that does not know `options` ignores
it and answers as it always did. Nothing in it is a credential: a model is named, and reached
through the gateway. A harness pointed at the gateway sends `options.model` as the request's
`model` and `options.effort` as its `effort` for that turn; one with its own models may map
`effort` to whatever it has (a step budget) or ignore it. An attachment is a file the person
handed over: `handed_over_by: "person"`, `via` and `at` are its provenance, which makes it a
valid source under the egress rules, as the person's own words are. `path` is readable by a
harness running as the person; `content_b64` carries a file up to 1 MiB (4 MiB a turn) for one
that runs as an account of its own. `harnesses/lib/yantrik_harness.py` gives a handler
`turn.model`, `turn.effort` and `turn.attachments`.

A turn to a mind the person granted its memory also carries `turn.memory_credential` (the `mem-`
credential, #447) for that mind's memory server alone: the Mind's front presents it at
`127.0.0.1:7440/mcp` (`harnesses/mind`, #1910). It is a secret like the agent token: never shown to
the model, never logged.

## Notices: a card for the person, outside any turn

A mind that has something to say while no turn is running (a reminder the person asked for, the
result of a job they handed over) sends a **notice**: a short card with an id, a family, a reason
and at most one harmless button. It does so only when `harness.attach` answered with
`features: ["notice_inbox_v1"]`; an older desktop sends no `features`, and that means no. The
design, and why each rule is what it is, is design/initiative-inbox-2026-10-16.md.

```json
{"session": "s4-…",
 "notice": {"notice_id": "rem-2026-10-16-0001", "family": "reminder", "title": "Stretch",
            "body": "You asked me at 14:02 to remind you to stretch.",
            "why": "You asked for this reminder.", "evidence": ["task:41"],
            "attention": "interrupt", "useful_until": "2026-10-16T19:30:00Z", "supersedes": null,
            "action": {"label": "Open note", "kind": "open_note", "ref": "n-7f3a"}}}
```

- `notice_id` is yours, 1–96 of `[A-Za-z0-9._:-]`, and the dedupe key: the same id again from
  you is answered `{"stored": true, "duplicate": true}` and changes nothing. To change a card,
  send a new id with `supersedes` naming the old one (only your own; anything else is ignored
  and listed in `clamped`).
- `family` is one of `reminder`, `delegated`, `machine`, `calendar`, `discovery`,
  `start_of_day`; anything else is refused, because the person's settings could not apply to it.
- `title` (one line, 80) and `why` (one line, 140, shown as "Why you got this") are required.
  `body` is cut to 45 words and 400 characters; `evidence` to 5 refs of 300. What was cut comes
  back in `clamped` (`["body", "evidence[2]"]`) and is kept on the card.
- `attention` is what you ask for, `interrupt` or `inbox` (the default). The OS decides, against a
  budget of two interrupts a day shared by every mind, the person's quiet hours and their
  settings, and records why.
- `action` only opens something, by the shell, as the person: `open_file` (a regular file under
  their home), `open_event`, `open_note`, `open_url` (http/https; the button shows the host). Any
  other kind is dropped, listed in `clamped`, and the card still lands.

The answers are results, never errors: `{"stored": true, "notice_id"}` once it is on disk;
`{"stored": false, "retry_after_secs": N, "why"}` to try again later (20 an hour and 200
undismissed per harness, or the store is unavailable); `{"stored": false, "refused"}` not to.

Every `poll` answer carries `initiative: {quiet, off, inbox_only}`, the person's settings, so a
change reaches you within one poll. When the person responds to one of your cards (`useful`,
`not_useful`, `not_now`, `never_family`, `inbox_only`, `wrong`, or `dismissed` and `expired`
without a button), your next poll carries it in `notice_feedback`. It keeps coming, across
restarts, until a poll sends `feedback_ack: <seq>`. No other harness sees it.

A plain `{text}` notice through `harness.event` still works. With a turn in flight it is the
agent's status line, as before. With none, it is stored as a `delegated` notice in the inbox,
titled with its first line, and answered `{"kept": true, "stored": true, "notice_id": "os-…"}`.

## Rules worth knowing

- **`id` is what a person types to select you**, so it cannot be empty or contain spaces.
- **You cannot attach over a built-in.** The companion is compiled into the shell; a client
  taking its id could leave a machine with no working mind and no way to say so.
- **`desktop` is not an id you can take.** The OS files its own notices (the calendar's
  reminders and heads-ups) under it; a harness attached as `desktop`, shared or not, would post
  as the calendar. The attach is refused, and the notification store refuses any post or
  feedback poll under it from the socket too.
- **Re-attaching under the same id replaces the old you.** That is what a harness that crashed
  and came back should get, and any turn the old one owed is failed rather than left hanging.
- **Stop polling and you are dropped** after 90 seconds, with anything you owed failed so nobody
  is left waiting on an answer that is not coming.
- **Nothing waiting is an ordinary reply**, not an error. You will poll far more often than a
  person types.
- **A tool call is a line of the answer beginning with `⚙️`.** `chunk` carries text and nothing
  else, so a call goes into the text: `⚙️ os_act studio.generate {"args":{"prompt":"a red
  kite"}}` — the tool's name, what it touched, and the rest of its arguments as one JSON object
  on the same line, which is what `harnesses/lib/yantrik_harness.py`'s `tool_trail` writes. The
  shell renders that line as the call — name, target, `key="value"` — cut to the panel's width,
  with the whole arguments a click away, and reads the same calls out under `calls` in
  `describe shell`'s `conversation`. It also understands Hermes' own progress lines
  (`⚙️ name...`, `⚙️ name: "preview"`, and the verbose `⚙️ name([...])` with the arguments on the
  line after), so a harness that already writes its calls down does not need this form. Anything
  a line carries is what the panel can show: Hermes in its default mode sends the name alone
  for an MCP tool, and the panel shows the name alone. A harness that also sends
  `harness.event` (above) keeps writing this line: the event is the call's card in the Agents
  view, the line is the call in the text, and `turn.tool_start` writes both.

## Five harnesses exist

**Yantrik Mind** attaches from its own process (`crates/mind-core/src/harness.rs` in its repo).
It is the reference for a mind written in Rust that already has its own model and memory.

**Hermes Agent** attaches through a plugin this repo ships, `harnesses/hermes`, because Hermes
is a gateway with its own platforms (Telegram, Slack, IRC) and this makes the desktop one more
of them. *Install* on its row installs Hermes itself when it is not there, then the plugin
(`harnesses/lib/install/hermes.sh`). By hand, on a machine that already runs Hermes:

```sh
cp -r harnesses/hermes ~/.hermes/plugins/yantrik
hermes plugins enable yantrik-desktop
systemctl --user restart hermes-gateway    # or however Hermes is started
yos act shell use_harness id=hermes        # once it appears in the picker
```

Hermes keeps its model, endpoint, keys and memory in `~/.hermes`, as it always has. The plugin
reads none of it except the model name, which it passes as the `detail` the picker shows.

On a machine with the mind account (`yantrik-mind`), Hermes's gateway runs as that account, as the
system service `hermes-gateway`, with its `~/.hermes` in `/var/lib/yantrik-mind/harness/hermes` and
the desktop at the mind door only (#411; `harnesses/hermes/README.md` has the details and what stops
working). A new harness follows `config/systemd/hermes-gateway.service` and
`deploy/yantrik-os/harness-isolation.sh`.

**Give the desktop platform the desktop's tools, not Hermes's own.** Hermes arrives with a
`terminal`, `file`, `code_execution`, `browser` and `web` toolset of its own. On this desktop
they are a second, ungraded route to everything the apps already offer — and each `terminal`
call stops on Hermes's own approval, which reaches the person as a paragraph of text to answer
with `/approve`, five minutes at a time. The first long job given to it (research, slides,
calendar, a checklist) spent most of its life waiting on those. With them off it did the same
job through the Terminal, Browser, Presentation, Calendar and Notes *apps*, where every action
carries the app's grade, the person's mode decides what is asked, and the work is on screen.
The `hermes tools` command does not know plugin platforms, so set it in `~/.hermes/config.yaml`:

```yaml
platform_toolsets:
  yantrik: [skills, todo, memory, session_search, clarify, delegation, yantrik_os]
delegation:
  max_iterations: 25        # a research sub-agent that may take 50 turns will take 50
```

`delegation` is worth keeping: a sub-agent inherits the desktop's tools, so "spin up a research
agent" works and its work is as visible and as graded as the parent's.

Two things a gateway-shaped harness has to get right, both learned by running one:

- **Close every turn exactly once.** The desktop is waiting on the turn it handed over, and a
  gateway has paths that answer without going through its own completion hook — a `/stop`, a
  command answered inline. Anything that leaves a turn open leaves the desktop waiting forever,
  and a heartbeat keeps it waiting convincingly.
- **A message that arrives while you are working is a turn too.** Queueing it behind the current
  one is fine for a chat app, where nothing is owed; here the turn it came from is owed an
  answer. Answer it — even if the answer is "still working on the last one". (The desktop now
  does the queueing itself — a conversation is handed one turn at a time, and only `/stop`
  arrives mid-turn — so this is the rule for an older desktop, and a backstop for this one.)

**Pi** (`harnesses/pi`) is the [pi coding agent](https://www.npmjs.com/package/@earendil-works/pi-coding-agent)
driven over its RPC mode: `pi --mode rpc` on a pipe, one JSON line per message, each desktop turn
fed in as a `prompt`. It assumes Pi brings everything — provider, key, model, session, loop — and
that the harness's whole job is carrying text and closing turns.

Pi has no MCP client, so the desktop's tools reach it through a Pi extension
(`harnesses/pi/extension/yantrik-os.ts`) that asks `yos-mcp` for its tool list and proxies every
call to it. The extension decides nothing: modes, grades, cards and the taint rule stay in the
bridge, which is the only place they can be kept correct.

Pi's own tools are off (`--no-builtin-tools`) unless the person turns them on, and when they are
off and the bridge offers `run_command` — Pi is running as one of the person's agents — the
extension registers a `bash` of its own with Pi's exact shape (`{command, timeout?}`, timeout in
seconds, none by default) on top of `run_command`. Pi keeps the tool it was trained on, answering
as Pi's does ("Command exited with code N", "Command timed out after N seconds", the command
stopped), and the command runs in the agent's terminal in its pane. A command that stops to ask
for input comes back still running, saying so, rather than hanging: the person can answer it in
its card. With Pi's built-in tools on, the extension never shadows them.

Pi runs in a working directory of the desktop's own, `~/.local/share/yantrik/minds/pi/<conversation>`,
so a person's `~/CLAUDE.md` does not steer it (#183). That directory is inside Yantrik's own data
tree, which no agent reads or writes through the desktop's file tools (#942): Pi's own tools work
there as before, but a file Pi writes there cannot be opened in the Text Editor, Files, Spreadsheet
or any other app on Pi's request. Write work the person should see, or that an app should open, to
a folder in their home such as `~/Documents`.

Three things it taught, all about ending:

- **An agent has more ways to finish than to start.** `agent_settled`, an `agent_end` that is
  never followed by one, a `response` that says the prompt was refused, and the process exiting
  are four different endings, and each one is a turn the desktop is holding open. They all have
  to arrive at the same single close.
- **Silence is not an ending, but it has to become one.** A harness that waits forever on a mind
  that has stopped talking leaves the person watching a cursor. Failing after a while is worse
  than answering and better than hanging — and the timeout has to exceed the longest legitimate
  silence, which on this desktop is an `os_act` waiting about 270 seconds for someone to answer
  an approval card.
- **A harness must not answer a dialog.** Pi can open its own `confirm`, and answering it is the
  most natural thing in the world to automate. It is declined, and the question is repeated into
  the conversation instead: this desktop already asks for permission in a way the person sees and
  the machine records, and a second approval path that nobody can see is worse than an
  inconvenient one.

Pi's own `bash`, `read`, `write` and `edit` are off by default, for the reason in the Hermes
section above — on this desktop they are an ungraded second route to what the apps already do.
Turning them on is one line in `~/.config/yantrik/pi.json` and is the person's call.

**DeepSeek** (`harnesses/deepseek`) is the opposite end: no agent, just a model. It is a plain
tool-calling loop over an OpenAI-compatible `/chat/completions` — stream the answer, collect the
tool calls, run them through `yos-mcp`, append the results, go again — and it is the reference
for attaching something that is only an endpoint and a model name. Nothing in it is
DeepSeek-specific but the defaults; it is tested against a fake server and runs unchanged against
any OpenAI-compatible endpoint, which is how it can be exercised on a machine with no DeepSeek
key at all.

What it assumes, and what that cost:

- **Tool calls arrive in pieces.** A streamed `tool_calls` delta splits the function name, the
  id and the arguments across chunks, several calls can be in flight in one assistant message,
  and some providers resend the whole name on every chunk instead of a fragment. Concatenating
  blindly turns `os_act` into `os_actos_act` and the call comes back as an unknown tool.
- **A model's thinking is not its answer.** `reasoning_content` is dropped rather than streamed:
  the person asked a question, and on a panel the deliberation reads as rambling.
- **The key exists in exactly one place.** It goes in the `Authorization` header and nowhere
  else — not into a log, a chunk, an exception, or the conversation history if the provider
  echoes it back. Every string the module can produce is redacted, and a test drives the whole
  loop against a server that deliberately echoes the header to prove it.
- **Everything the mind reads goes to the provider.** Every tool result — the note it opened, the
  page it read, the calendar it looked at — is in the next request, because that is what a
  tool-calling loop is. The README says so in those words, and the config file is the person's
  rather than the machine's.

It is also where the **decider** is, because this is the harness whose loop is small enough to
see the seam in. A `decider` block in `~/.config/yantrik/deepseek.json` names a decision model —
Jev (`POST /v1/systemone`, TypeSafe), Kev (the same wire, served locally) or a `/v1/decide`
endpoint — and each step it is asked, in one request, whether the request is finished, which app
the next step uses, and which of that app's actions. Above a confidence gate the chat model is
then given `os_act` as its only tool, with `tool_choice` on it and the app and action already
fixed in the schema, so all it writes is the arguments. Below the gate the generative tool call
happens exactly as before and the disagreement is logged. No block means none of it runs, and
the whole thing is tested offline against a fake System One server.

**It picks; it does not write.** That line is the design and not a caveat. The decider chooses
among things the desktop already published — an app in `os_apps`, an action in `os_describe` —
and answers one yes/no question; every word that reaches an app is still the generator's. Four
things that shape carries with it:

- **A decision model can only choose an option it was given**, so the option list has to be
  complete or not offered at all. An `os_describe` answer that was too long to keep whole is a
  partial action list, and a partial list is worse than none, because it does not make the
  answer uncertain — it makes it confidently wrong. `none of these` is always among the apps,
  which is what turns "nothing here applies" into an answer rather than a wrong app.
- **The cheap half cannot depend on the expensive half's habits.** Attached to a live desktop,
  Kev answered nothing at all on the first real question put to it: the system prompt asks the
  model to start with `os_apps`, and a model that already knows this desktop went straight to
  `os_describe` — a good answer that left the decider with no list of apps and nothing it could
  be asked. So the harness reads `os_apps` itself at the start of a question, once, when the
  conversation does not already hold a listing. It shows in the trail like any other tool call,
  because a tool call the person cannot see is worse than a line they did not need.
- **Standing aside has to be as loud as falling back.** The first version of this returned
  quietly when there was nothing to ask, and the failure above was invisible in the journal —
  indistinguishable from a decider that was asked and disagreed. Every step the decider is not
  asked now says so and why.
- **Questions in one request cannot read each other, and the id is not sent to the model.** So
  each question's instructions carry their whole meaning, and the speculative ones say so —
  "suppose the next step is taken with `calendar`, whether or not another app would be a better
  choice; that is decided elsewhere".
- **A refusal is not a thing to decide around.** After a `REFUSED` the decider is stood down for
  the rest of that question. What a refusal means is in the system prompt, which the generator
  reads and the decider is not shown, and the wrong reading of it — another route to the same
  thing — is exactly what a fast pick would produce.
- **The gate is the whole of the protection, and it is a probability rather than a measured
  accuracy rate.** A pinned step is a step the model is forced to take, so the only honest thing
  to do with the number is log it: one line per step with the pick, the probability, the latency,
  whether the gate held, and what the generator picked on every step where both of them did.

**OpenClaw** (`harnesses/openclaw`) is the local-first personal agent: a gateway daemon on
127.0.0.1, a primary agent that spawns sub-agents, its own channels, and persistent memory. It is
the only one attached with `memory=true` and the only one whose tools this repo does not carry —
OpenClaw has an MCP client of its own, so `yos-mcp` is registered in the person's
`~/.openclaw/openclaw.json` under `mcp.servers` with `env.YOS_MCP_REQUESTER=OpenClaw`. Nothing
about that passes through this harness, which is the right shape: a mind that already knows how
to hold tools should be given the tools, not a proxy for them.

This harness was written on a machine with no OpenClaw checkout and no network, and then run
against **OpenClaw 2026.9.1** on the live image. Everything below is what that install does;
where it disagreed with the blind version, the disagreement is recorded rather than quietly
fixed, because the failure modes are the interesting part.

- **`openclaw agent`'s flags were guessed wrong twice, and `--json` is not a stream.** The
  message is `--message <text>`, not a positional; the session is `--session-key <key>`, and
  there is no `--session`; and `--json` prints one indented JSON document when the turn is over
  (`{runId, status, summary, result: {payloads, meta}}`). A JSON-lines reader pointed at that
  document fails on every line and emits each one as text, so the first thing the person would
  have seen on this route is the raw JSON in their chat panel. The harness now collects stdout
  whole, and a run that prints nothing readable is reported as that rather than as an empty
  answer — an empty bubble cannot be told from a hang.
- **The tool trail exists on one route and not the other, and it says so.** The CLI route builds
  it from the run's own `result.meta.toolSummary`, which names the tools and not their arguments.
  The gateway route has none: OpenClaw's internal tool calls stay internal on that surface.
- **The streaming route is HTTP, not the WebSocket, and that is an authorization fact rather
  than a spelling one.** The gateway's control plane is `{type:"req", id, method, params}` at the
  bare root path — the blind envelope was wrong, and so was the path probing. But correcting the
  spelling would not have helped: a `connect` carrying only the shared gateway token is accepted
  with `auth.scopes: []`, so `chat.send` answers `FORBIDDEN / missing scope: operator.write`.
  Scopes come from device pairing — an Ed25519 identity signing a challenge-bound payload,
  approved with `openclaw devices approve` — and there is no Ed25519 in the standard library.
  The harness therefore uses the gateway's OpenAI-compatible route,
  `POST /v1/chat/completions` with `stream: true` and `x-openclaw-session-key`, which OpenClaw's
  own docs describe as "a normal Gateway agent run (same codepath as `openclaw agent`)". It is
  off until `gateway.http.endpoints.chatCompletions.enabled` is true, and the 404 that says so
  names that setting.
- **Tools are gated by the tool profile, not by a dashboard approval.** The blind version told
  people to approve a scope on the gateway's dashboard; there is no such step. A configured MCP
  server is a plugin-owned tool under `bundle-mcp`, and `tools.profile` decides whether the agent
  sees it — `minimal` plus `alsoAllow: ["bundle-mcp"]` is what leaves OpenClaw with the desktop's
  eleven tools and none of its own ungraded shell, file and browser tools. OpenClaw also prefixes
  a server's tools with its name, so the desktop's `os_apps` reaches the model as
  `yantrik-os__os_apps`; the harness's preamble names them that way, because a mind told to start
  with a tool it cannot see spends its first turn guessing.
- **An unrecognised event is reported as unrecognised.** The failure this exists for is a
  protocol mismatch that looks exactly like an agent which has gone quiet: a decoder that
  silently drops what it does not know turns a five-minute config fix into an afternoon.
- **A daemon that is not running is an answer, not a wait.** Connecting is retried with backoff
  and then the turn is failed with the sentence that names the command to run, which is the whole
  difference between a harness a person can debug and a cursor that never stops blinking.
- **Ending a stream is not the same as closing it.** Two versions of one bug. The shared
  `end_process` closes a child's stdout before terminating it, which deadlocks when a reader
  thread is blocked inside that stream, so the CLI route signals the child first. And
  `http.client` hands the socket to the response for any reply that will close the connection,
  clearing `HTTPConnection.sock` — so `conn.close()` on a live stream is a no-op and the reader
  blocks forever. The gateway route keeps the socket it captured before `getresponse()` and shuts
  that down. A `/stop` that leaves the reader blocked is a turn that never closes.

All four ship as source in the image and none is started: a machine that has not been configured
never talks to a provider. `harnesses/lib/yantrik_harness.py` is the half they share — attach,
poll, heartbeat, `/stop`, `/new`, the MCP client, and one `_close` that every path out of a turn
goes through — and `harnesses/tests` runs all of it offline against a fake desktop, a fake
bridge, a fake chat API, a fake System One endpoint, a fake `pi` and a fake OpenClaw gateway. The
fakes answer the way the real things answered when each harness was run against them, which is
the only reason the offline suite is worth anything: a fake that agrees with a guess proves the
guess is self-consistent and nothing else.

Pi and DeepSeek both hold conversations and send events. **Pi** runs one `pi --mode rpc`
process per conversation, started with that agent's `YANTRIK_AGENT_TOKEN` when its first message
arrives and stopped when the desktop ends it; `tool_execution_start / _update / _end` become a
card each (Pi reports a running call's output accumulated, so only what is new is sent), its
`thinking_delta` a folded thinking line, and each assistant `message_end`'s usage a `usage`
event. **DeepSeek** keeps a history and a `yos-mcp` bridge per conversation (the bridge is where
the token goes), sends each tool call it runs as a card with its result, `reasoning_content` as
thinking, and the token counts the API reports at the end of the stream
(`stream_options.include_usage`; `"include_usage": false` in its config for a server that
rejects the field).

## Installed means proved (#677)

Every harness's *Install* (`harnesses/lib/install/<id>.sh`) does the same four things with no
question: the model step (`wire_model`, #675's, skipped with a line where the image lacks it),
YantrikDB as its memory from the image (`/opt/yantrik/memory`, nothing fetched), the desktop
channel paired with the owner only, and three proofs:

| Proof | What is seen | Passes as |
|---|---|---|
| Can it answer? | one real call through the model gateway, when the model step ran | `connected · <model>`, or `model: its own` |
| Can it remember? | a note written through the harness's own memory path, recalled, deleted | `memory · YantrikDB · recalled` |
| Can it reach the desktop? | the harness listed as attached by the desktop (an attach on the harness socket) | `paired` |

`python3 /opt/yantrik/share/harnesses/lib/proofs.py <id> --json` is the one call the Settings row
and the onboarding summary make; each failure carries its one-press fix (`install`, `configure`,
or `restart` with the command). Only when all three pass does the install write
`~/.local/state/yantrik/harnesses/<id>/installed`, which every manifest requires, so a row reads
installed only once it was proved. `revert.sh <id>` puts back every file the install wrote.

Each harness keeps its YantrikDB in a file of its own (`~/.local/share/yantrik/memory/<id>.db`):
the engine keeps its index in the process that opened the file and does not see another
process's later writes, so one shared file would give each running harness a different memory.
The person's one shared memory is the `yantrik` mode through the memory server, which waits on
the tamper-proof door (#586). Every write carries its harness as provenance (`source`).

## What is not here yet

Tasks, approvals as a first-class message and automations are designed
(`design/hermes-on-yantrik.html`, `design/agents-workspace-2026-09-23.md`) but not in the
protocol: an approval is drawn by the shell from the act that needs it, and a long task is one
turn with its progress streamed as text and events. Hermes and OpenClaw hold one conversation and
send no events yet; their calls reach the pane through their trail lines.
