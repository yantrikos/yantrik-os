# Yantrik Mind

The first-party mind. It is not a harness of ours to install: the image carries it beside the OS
in `/opt/yantrik-mind`, with its user units and nothing enabled or started. Its account, its egress
rules and its system unit `yantrik-mind.service` are laid down by `yantrik-update` (`reconcile`,
`migrate-minds`), and so is the first start: `yantrik-update harness start mind`, which Install and
choosing the Mind ask for, lays them down first when they are not there yet, so nobody is sent to a
terminal. There is no first-boot service for it.

Its memory is its own YantrikDB, `/var/lib/yantrik-mind/mind.db`, under the Mind's account: the
person cannot read that directory, and the Mind's unit cannot reach `/opt/yantrik/data`. Every
other mind gets YantrikDB too, a file of its own (#677).

Its model is set by an install only when it has none: a Mind that attaches saying it needs a model
(`needs_model`, #2033) is given the person's pick, through the gateway, like every other mind. The
engine may not have opened its memory socket when the front attaches, so the desktop asks again for
about 30 seconds, and at the next start of the shell when that was not enough. A Mind that already
has a provider keeps it until the person chooses "Use Yantrik models" on its row (yantrik-mind E.PROV2:
loopback only, kept as a provider of its own, never as its local private lane).

**Settings → Minds** lists it with *Install*, which runs `harnesses/lib/install/mind.sh`:
it checks the service is running and that the Mind has attached to the desktop, and records it
as installed only then. When the service would not start, the row says why, and the Companion goes on
answering.

Once attached, it is offered for *Use* like any other mind (`yos act shell use_harness id=mind`).

**The default (#2039).** On a new machine whose image carries it, the Mind is the default mind: after the
first run's model step the desktop runs the same job as *Install*, which takes seconds, downloads
nothing and needs no internet, and the Companion answers until the Mind's proofs have passed. Nobody
is switched: a person who ever chose a mind, and a machine where Hermes or another mind was set up or
begun, keeps what it has. The rule is `default_for` in `crates/yantrik-ui/src/default_mind.rs`. The
desktop keeps that it set the Mind up as the default in `~/.local/state/yantrik/default-mind.json`
(written whole, then renamed over), and `yantrik-update` reads it, beside `preferred_mind`, to keep the
Mind running after an update. The Mind takes over the conversation, and an update keeps it running,
only once it was seen to answer (`answered` in that record): its model is wired and the gateway would
take its call. Until then the Companion answers and the row says what is missing: no model picked, not
connected to it, or sharing with that account off. A record that is missing, empty or cut is never a
reason to stop a Mind that runs.

## The front (#1910)

By default (since December 2026) `yantrik-mind-launch` starts two processes in
the one unit, as `yantrik-mind`: the engine with `YM_HARNESS=off`, and the **front**
(`yantrik_mind.py`), the plain tool loop DeepSeek runs too (`harnesses/lib/plain_loop.py`), which
alone attaches as `mind`. The engine ending ends the front and the unit restarts. The front ending
ends the engine and starts both again inside the launcher; a front that ends three times within a
minute, or is not there, is given up on: one line in the journal, and the launcher becomes the
engine answering the desktop itself, as in `engine`, so a front that cannot start never takes memory
and reminders down or runs the unit into systemd's start limit.

`YANTRIK_MIND_FRONT=engine` in the Mind's own settings (or a drop-in of the unit) goes back to the
engine answering by itself; `plain` asks for the front whatever else is set. With neither, a Mind
that somebody set up for what the front does not do stays with the engine, and the journal says
why: a Telegram line, a mail or GitHub account of its own, Home Assistant, Immich, a model that is
not one of the desktop's accounts, another server in `mcp.json`, or a reminder or goal the engine
still owes (it alone can deliver those; the choice is made again at each start).

- **From the person's phone** (`away.py`, #2211): a chat of its own. It has the tools that look and `memory_recall`, is told to
  answer shortly, and tells the desktop at the end what it read; the desktop decides what goes out. A turn at the desk is
  the same bytes as without it. Every such turn says how it is now: whether the screen is locked, what is
  open then and what is shut (`origin.locked`), each with the sentence to say.
- **Voice**: `voice.txt`, only what this version does (design ARCH9, section 7), then the shared
  everyday and files lines, then how to use memory. The prompt is the same bytes every turn; the
  machine's state now goes with the message.
- **Model**: the one picked for `mind` in the desktop, through the gateway, by the hand-over the
  engine takes (`POST /provider`, which writes `YM_GATEWAY_URL`, `YM_GATEWAY_KEY` and
  `YM_PRIMARY_BRAIN=yantrik-gateway:picked` in the Mind's settings). The front reads those lines
  each turn and nothing else, and only from a loopback gateway.
- **Tools**: the bridge in few words (`YOS_MCP_BRIEF`), and of those only the everyday ones at first. The browser's, other minds',
  the workshop's and three rare ones join the list when a chat needs them (`lean.py`, #2058); `test_mind_lean.py` holds the size.
- **Memory**: the engine's, at `127.0.0.1:7440/mcp`, as `memory_remember`, `memory_recall`,
  `memory_beliefs`, `memory_explain`, `memory_forget`, with the per-turn `mem-` credential the
  desktop issues with the turn. Never the machine token. With no credential, or no answer in 2 s,
  the turn goes on without them. A read marks the conversation private-read (`taint_mark`, as the
  bridge does) before the model sees it; if the mark cannot be made, the result is withheld.
- **Account**: the front refuses to start from any account but `yantrik-mind`.
- **The engine's own loops**: in `plain`, the launcher turns off the ones that call a model or
  speak unprompted (`YM_PROACTIVE`, `YM_KNOCK`, `YM_PATTERNS`, `YM_DMN`, `YM_HOME_WATCH`,
  `YM_HA_EVENTS`) unless the person's own line says otherwise.
  The engine's own Telegram line is removed in `plain`, and `YM_RESOLVE_SECS` and
  `YM_PROFILE_REFRESH_SECS`, which no switch turns off, are pushed out ten years.
- **Memory, round 2**: a refusal from memory (not allowed, bad arguments) is given to the model in
  its own words and memory stays up; only no answer, a broken answer or a refused credential is an
  outage. The read tools are offered in the main chat only, because only there can the desktop
  record a read (`follows: true`); in any other chat `memory_remember` alone is. An error result of
  a read is marked like any read, and `forget` is marked before it runs. A remember has 5 s and, if
  unanswered, is "could not confirm it was saved". The front, not the model, sets a remember's
  `source`: `read` in a turn that has used any desktop tool but the app list (or was handed notes),
  `user` otherwise. The memory session is closed at the end of each turn, and failures go to the
  journal (never the credential).
- **Reminders** are not the Mind's to deliver: "remind me" is a calendar event with
  `reminder_minutes` 0, which the OS delivers for every mind, also after a restart.
