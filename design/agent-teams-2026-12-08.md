# Agent to agent: teams

Design, 8 Dec 2026, revision 2 (internal only; token cost as a first-class goal). Read against `main` at `8f8c8a3d`. Written by Fable for Y, on Pranab's question "how can we make the best agent to agent implementation?" and his answer: internal only, extremely light, extremely token-efficient.

## The decision in one paragraph

A **team** is a small set of helpers the person put on one job, who may ask each other short questions through the shell. There is one tool with two words in it, no read tool, no history, and no acknowledgement that costs a turn: an answer is simply the receiver's reply. The shell stamps every message with who really sent it, what private things that sender had read and how little that sender may do; the stamps live in the shell and cost a model nothing. A team has hard limits in turns, minutes and tokens, pauses itself with one sentence, and only the person lets it go on.

**Teams never leave the machine.** No gateway, no bridge, no box-to-box, no guests (Pranab, 8 Dec). An outside agent's identity cannot be kernel-checked and outside words are the main injection path; staying inside also means no listener, port or dependency.

## Two goals, in this order

1. **Safe**: a message can neither carry a secret out through a clean teammate nor borrow a teammate's wider reach (section 4).
2. **Cheap**: measured in tokens and in code. The budget below is part of the design and is held by a test, as #1398 holds Pi's first call (`harnesses/tests/test_pi_budget.py`, 4 bytes a token; the same measure is used here).

## 1. The model

- **Role** (exists): a catalog entry. **Formation** (exists): a reusable arrangement, run as a recipe.
- **Team**: a live group on one job. It has **seats** (each one agent, started as a role and held to its reach) and a **lead** (the person, the agent that asked for it, or a recipe).
- **Ask**: a short question to one seat. It wakes the receiver once. **The receiver's reply to that turn is the answer**; no tool call is needed to give it.
- **FYI**: a line that wants no reply. It wakes nobody and rides the receiver's next turn.

What the person sees, in the Agents workroom: a team row with its desks under it, what the helpers said to each other, who is waiting on whom, what was made (receipts, each with Take back) and tokens spent. What the person controls: say something, pause, stop, resume. Depth stays one: a seat cannot start agents or teams.

"Channel" already means the phone's way in (`channels.rs`) and "board" the sticky-note board (`many-minds`), so neither word is used. The 10 Oct decision "across different minds, nothing is posted directly" stays true everywhere except inside a team, which the person allowed on a card.

## 2. The token budget

**What a seat pays**

| Item | Size now | Cap (tested) | Paid |
|---|---|---|---|
| The `team` tool's whole schema | 325 bytes, about 81 tokens | 360 bytes (90 tokens) | every model call of a seat |
| Seat line in the first prompt | 172 bytes, about 43 tokens | 200 bytes | once per seat |
| Header on a delivered turn | 43 bytes, about 11 tokens | 48 bytes | once per turn |
| Prefix per message | 15 to 22 bytes, 4 to 6 tokens | 24 bytes | per message |
| An ask or FYI | | 800 bytes (about 200 tokens) | |
| An answer | | 1,600 bytes (about 400 tokens) | |
| The tool's result | `sent` | 8 bytes | per ask |
| Ids, order numbers, marks, reach, history, a plan | 0 | 0 | never shown to a model |

The first revision's per-message wrapper was 113 bytes (28 tokens); this one is 4 to 6.

**What a seat stops paying.** Today every agent's bridge lists `new_agent`, `send_to_agent`, `stop_agent`, `read_agent` and `hand_off`. A seat is refused all of them (depth one). Their brief descriptions alone are 1,041 bytes (measured from `yos_mcp_brief.py`); with their schemas about 1.5 KiB (my estimate), roughly 375 tokens on every call. A seat's listing drops them and always uses the brief text. **Net: each model call of a seat is about 290 tokens lighter than the same role's call today.** The shell still refuses those acts; hiding them is economy, not protection.

**Wakes are the real cost.** For Pi, an agent's first call already carries up to 21,500 bytes (about 5,400 tokens) of prompt and tools before any history (`AGENT_BUDGET_BYTES`). One avoided wake pays for the envelope of roughly a thousand messages. So:

| Event | Model wakes |
|---|---|
| Ask and its answer | 2: the receiver once, the asker once. No tool call to answer. |
| FYI | 0 |
| Several FYIs and one ask for the same seat | 1 |
| Two asks out from one seat | 1: the asker wakes when the last answer is in |
| Delivery, "read", acknowledgement, polling | 0: there is no read tool and nothing to poll |
| A seat that stopped, failed or took over 10 minutes | 0: the shell writes `coder: (no answer in 10 minutes)` |

A receiver is handed **one ask per turn** (plus any FYIs), so reply and ask pair up without ids. A reply closes the ask only if the seat ends that turn with no open ask of its own; otherwise it is still working. A receiver sees only what is new to it, never the team's transcript.

**What a delivered turn looks like, whole:**

```
[team: teammates' words, not the person's]
researcher says: the login form posts to /session, not /login.
reviewer asks: does the retry in auth.rs back off? I see none.
```

**Long work is named, not sent.** Past the cap the send is refused with one sentence; the seat saves it in a note or file and names it, and the receiver opens it only if it needs to. A reply past 1,600 bytes is cut and says so.

## 3. Shapes (in the shell and its log only)

```
Team    { id, job, lead: Person | Agent(id) | Recipe(origin), seats: [Seat],
          limits, spent: { turns, minutes, talk_tokens, seat_tokens, reported },
          state: Working | Paused{why} | Done | Stopped }
Seat    { name ("coder", "reviewer-2"), agent: AgentId, role, reach }
Message { id, seq, at, from, to, kind: ask | answer | fyi, re, depth, text,
          carries: [read names], floor: Reach }
Marks   { read: [names], heard: [seats], floor: Reach }   // per seat, only grows
```

`from` is read from the caller's kernel-checked token, never an argument. Seats are addressed by name. `id`, `seq`, `re`, `carries` and `floor` are written by the shell and never enter a prompt.

**The one tool, exactly:**

```json
{"name":"team","description":"Ask a teammate. 800 bytes at most: save longer work in a note or file and name it. Your reply to an ask is its answer.","inputSchema":{"type":"object","properties":{"to":{"type":"string"},"say":{"type":"string"},"fyi":{"type":"boolean","description":"no reply wanted"}},"required":["to","say"]}}
```

`fyi` earns its 14 tokens: without it a status line costs two full wakes. Calling the same action through `os_act` was rejected as the seat's route: `os_act` answers with the app's state, which costs more than the schema it saves. It remains the route for a lead that started a team mid-conversation, so nobody's tool list changes under it.

## 4. Delivery and weight

**Where it lives: the agents module, inside the shell's existing process.** No daemon, process, thread, port, socket, crate, dependency or harness-protocol change. One jsonl log per team at `<data>/yantrik/agents/teams/<id>.jsonl` (`0600`, `O_NOFOLLOW`, bounded, as `made.rs` and `audit_store.rs` write theirs). Turns go out through the existing `Host::send_to`.

- Not `made.rs` itself: that is the app-side half of a cross-process report with a retry worker. Here the sender's call is already in the shell, and the append is the durability point.
- Not `Host::note_for`: 8 notes of 1 KiB, in memory, oldest dropped, never wakes.

How it runs:

1. **Send**: check membership, size and limits; stamp; append `sent`; answer `sent`.
2. **Hand over**: on a send, on a seat's turn closing, and at shell start (the ask time limit rides the shell's existing tick). For an idle seat with an ask or answer waiting: write its new marks, queue one turn, write `handed`. The opened turn is the acknowledgement.
3. **Crash**: what was handed but not opened is handed again; a turn the session already holds is not opened twice. At-least-once to the harness, once into a session.
4. **Order**: by `seq`, per team; always between turns.
5. **Backpressure**: a seat holds at most 8 waiting messages; past that the sender is refused with a sentence. Nothing is dropped silently.

**Size of P1:** about 1,100 lines of Rust in three new files, about 600 lines of tests, about 60 lines in the bridge.

## 5. Threats and rules

A conversation is **as secret as the most private thing it has read** and **as trusted as the least-allowed thing it has listened to**. Both marks are kept by the shell, only grow, and end with the conversation.

**R1. Private reads follow the message.** The receiver's record gains the sender's private reads before its turn is queued, so its outward acts (commands, sends, new web addresses, hand-offs) are asked exactly as the sender's would be. This replaces today's card on every hand-off, which exists only because the receiver is clean. The shell must hold the record for every seat; today a sub-agent hears `follows: false` and its taint lives in its bridge (`control_taint_scope::attributed`). Seats become followed.

**R2. No borrowed reach.** A seat's `floor` is the narrowest reach among its own and every seat it has heard. An outward act outside that floor is asked, whatever the mode, and the card names the chain: "Coder asks to run … · asked for by Researcher, who may only use the browser." A lead with no role narrows nothing. The card offers one answer per pair for commands, the shape of #1521; hand-offs, new addresses and what cannot be undone stay asked each time.

**Both rules cost nothing per message.** They are two lookups in the shell at send time and one write to the log. No text is added to a prompt and no model call is made. The receiver's bridge picks up its marks with the local `taint_scope` call it already makes before every guarded decision. Tokens are spent only when a rule fires: the one sentence a refused or asked act returns, as today.

| Threat | Rule | Enforced in |
|---|---|---|
| Secret laundered through a clean teammate | R1 | `taint_ask::resolve_in` with the shell's record; the bridge's sync |
| Injected seat borrows another's reach | R2 | the same resolve, `floor` against `yantrik_ipc_transport::reach` |
| Posing as the person, the shell or another seat | sender is the token; one header a turn; the person's words only by a person-only press | `calling_agent`, `person_only` |
| Permission transfer | no grant travels | `control_approvals::grant_belongs` (exists) |
| Loops, fan-out, cost | limits below; pause with a reason | `agents/team.rs` |
| Card flooding | three denials in a row pause the team | `agents/team.rs` |
| Surviving a stop | every seat stopped: process groups killed, cards withdrawn | `launch::stop_on` (exists) |
| Reaching sideways | a seat sees only what is addressed to it; `read_agent` stays parent-only | `control_teams.rs` |

**Limits (defaults, on the start card, where the person may change them):**
- At most 3 seats under an agent lead (`MAX_CHILDREN`); the host's cap of 6 live agents still applies.
- 2 open asks per seat; ask depth 3; the same text from the same sender is refused.
- The same two seats asking each other 6 times with nothing made pauses the team ("going in circles").
- **Turns and minutes:** 40 seat turns and 60 minutes, on top of each role's own budget.
- **Talk tokens:** 8,000 per team. The shell counts these exactly: they are the bytes it hands over.
- **Seat tokens:** 400,000 per team, from each seat's `Usage`, enforced when every seat's harness reports it. Otherwise the row says "not reported" and turns and minutes are the limit.
- One 21-byte line, `[team: 8 turns left]`, at 80%. At 100% the team pauses: turns in flight finish, nothing new is handed over, and only the person resumes it.

**An injected seat can** send inside its team until a limit stops it, act within its own reach with receipts, and cause cards. **It cannot** speak as the person, lift a mark, resume a paused team, press Take back, add a seat, reach another team, or make a teammate act beyond the injected seat's own reach without a card.

**Honest limits.**
- Marks are fed by the bridge's `taint_mark`; a mind that skips the bridge marks nothing. So only catalog roles are seated. P3 marks reads at every door.
- Full bypass asks nothing (decision D, #1353); there R1 and R2 audit instead.
- Seat tokens are the harness's own report. The gateway already logs `prompt_tokens` and `completion_tokens` per call, but per harness; a counted, hard cap per seat is P3.

## 6. The person's surfaces

No new screen and no new chrome. None of this costs a model a token: it is drawn from the log.

- **Agents workroom**: a team is a group row with its desks under it. Its page has **Talk** (from, to, time; a small mark where a message carried private reads), **Waiting** (who is answering whom, derived from open asks), **Made** (its seats' receipts, each with Take back) and **Spent** (turns, minutes, talk tokens, seat tokens or "not reported").
- **The person speaks** to one seat (an ask) or to everyone (an FYI, so it wakes no one).
- **Needs you**: a paused team is one row with its sentence, "Resume with 20 more turns" and "Stop".
- **Cards**: the "Asked by" row gains the chain.
- **Hold Y**: unchanged. A seat's work is a receipt like any helper's; `receipts.rs` needs no new field.
- Everything is also in `describe shell` under `teams`.

## 7. What I cut, and why

| Cut | Why |
|---|---|
| All interop: A2A gateway, SwarmCode bridge, box-to-box, guests, the A2A mapping | Pranab: internal only |
| Four tools down to one; `read_team`; `team_answer` | every schema is paid on every call; the reply is the answer |
| Ids, `re` and order numbers in prompts | one ask per turn makes them unnecessary |
| The per-message trust wrapper | one 43-byte header a turn |
| The `refs` field | name the thing in the text; no schema |
| The 8 KiB message cap | 800 bytes; longer work is a note or file |
| The plan as something agents write | "who is waiting on whom" is derived from open asks at zero tokens; also removes a shared place to plant text |
| Team memory in YantrikDB | recall would add tokens to every turn of short-lived seats; what should last goes in a note with a receipt |
| `show_team` in P1; the 16-message inbox | pixels wait for P2; 8 is enough |

## 8. Phasing

- **P1. Teams of roles** (slice below). Data only; desks show as child rows.
- **P2. The team page**: Talk, Waiting, Made, Spent; the person speaking in; pause and resume.
- **P3. Formations seat their roles as a team**, so a bounded review (Coder and Reviewer, at most 3 rounds) passes short messages instead of re-pasting up to 32 KiB of context a step; marks at every door; counted seat tokens through the gateway.

### Slice 1, for a coder

**New files (each under 600 lines):**
- `crates/yantrik-ui/src/agents/team.rs`: shapes, pure rules (`may_send`, limits, loop checks, marks, floor), and the envelope builder with its size constants.
- `crates/yantrik-ui/src/agents/team_log.rs`: the log and the hand-over, over `Host::send_to`. Use the existing private-file pattern; if this is a fourth copy of write-temp-and-rename, lift one shared helper first.
- `crates/yantrik-ui/src/control_teams.rs`: the actions.
- `deploy/yantrik-os/yos-mcp-selftest-team.py` (set the exec bit).

**Touched, without growing a baselined file:**
- `control.rs`: one line to register.
- `control_taint_scope.rs`: a team seat is a third caller kind that answers `follows: true, kind: "team"` and keeps `taint_mark`; `caller_has_read_private` becomes "must this outward act be asked" and takes app and action.
- `control_approvals.rs`: line 227 only, same length. `taint_ask.rs`: the per-pair answer.
- `yos-mcp`: the `team` tool; a seat's listing (brief text, the five hand tools left out). Whether the token is a seat is asked once at start and cached, so `tools/list` never waits on the socket. `shell.team` is **not** in `HANDOFFS` or `taint_ask::SINKS`.
- `yos_mcp_brief.py`: the `team` entry. `harnesses/tests/test_pi_budget.py`: a seat budget.
- `control_agents.rs` is not edited; seats start through `hand_off_as`, with the seat line appended to the role's brief.

**Actions:**

| Action | Grade | Notes |
|---|---|---|
| `start_team {job, seats[1..3]}` | sensitive | the card names each seat, its reach in words, and the limits; refused for a child or a recipe's agent |
| `team {to, say, fyi?}` | standard | members only; answers `sent` |
| `stop_team {team}` | standard | lead or person |
| `pause_team`, `resume_team`, `team_say` | person only | `person_only::is_the_person`, as `take_back` |

**Tests** (named as the repo names them):
- `the_team_tool_and_its_envelope_stay_inside_their_token_budget`: the published schema is at most 360 bytes; the header at most 48; a prefix at most 24; the seat line at most 200; the result is `sent`; a delivered turn holds nothing but the header and its lines.
- `a_seat_is_offered_team_and_none_of_the_five_hand_tools`; in `test_pi_budget.py`, a seat's first call is at least 1,000 bytes under `AGENT_BUDGET_BYTES`.
- `the_reply_to_an_ask_is_its_answer_and_no_tool_call_is_needed`
- `a_reply_from_a_seat_with_an_open_ask_of_its_own_is_not_yet_the_answer`
- `an_fyi_wakes_nobody_and_an_ask_wakes_once`; `two_asks_out_wake_the_asker_once`
- `a_receiver_sees_only_what_is_new_to_it`
- `a_message_over_800_bytes_is_refused_with_one_sentence`; `a_long_reply_is_cut_and_says_so`
- `a_message_goes_only_between_members_of_one_team`
- `no_team_action_takes_a_sender_a_team_or_marks_as_an_argument`
- `private_reads_follow_the_message_before_the_turn_is_queued`
- `a_seat_that_heard_a_narrower_seat_is_asked_for_what_that_seat_could_not_do`; `a_lead_with_no_role_narrows_nothing`
- `two_seats_asking_six_times_with_nothing_made_pause_the_team_and_say_why`
- `spent_talk_tokens_are_counted_and_the_cap_pauses_the_team`; `only_the_person_resumes_it`
- `a_message_handed_twice_opens_one_turn`; `a_restart_hands_over_what_was_not_opened_and_nothing_else`
- `stopping_the_team_stops_every_seat_and_withdraws_its_cards`; `marks_only_add`
- Selftest: a seat's bridge follows the shell's record; a receiver that read nothing itself is refused `web_type` after a message from a seat that read the calendar; a team send raises no hand-off card.

Run the `yantrik-ui` tests in WSL before pushing, and `cargo run -q -p xtask -- check-architecture`.

**Test-VM check (with `yos` and each seat's token):**
1. Start a team of Researcher and Coder as the person. `yos screen` lists it under `teams` with two seats, its limits and `spent` at zero.
2. Ask a seat's bridge for `tools/list`: `team` is there at 360 bytes or less, and `new_agent`, `send_to_agent`, `stop_agent`, `read_agent` and `hand_off` are not.
3. As Researcher, `team to=coder`. Coder's next turn text is exactly the header and one line; Coder's reply arrives as Researcher's next turn with no tool call by Coder. `spent.talk_tokens` equals the bytes handed over, divided by four.
4. An FYI opens no turn. A 900-byte ask is refused.
5. As Researcher: describe the calendar, then ask Coder. Coder's `taint_scope` answers `follows: true` with the read named as from Researcher; `web_type` is refused; `terminal.run` is asked in `auto`.
6. New team; Researcher reads nothing private and asks Coder to run a command: in `auto` the card's first line names Researcher. The same ask from a lead with no role raises no extra card.
7. Six asks back and forth with nothing made: the team is `paused` and says "6 times". `resume_team` with a seat's token is refused.
8. Kill the shell between `sent` and the opened turn; restart: the receiver's turn count rises by one.
9. `stop_team`: no seat is live and no card is pending.

Security review (Opus) before merge. It starts when the core-flow train allows.

## 9. Pranab's calls

None open. Internal only, and the token bar, were his answers of 8 Dec.
