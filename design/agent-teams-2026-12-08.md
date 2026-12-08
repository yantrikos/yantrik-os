# Agent to agent: teams

Design, 8 Dec 2026. Read against `main` at `8f8c8a3d`. Written by Fable for Y, on Pranab's question "how can we make the best agent to agent implementation?".

## The decision in one paragraph

The best agent-to-agent design for this OS is not a chat bus. It is a **team**: a small set of helpers the person put on one job, who may send each other short, addressed messages through the shell. The shell stamps every message with who really sent it, what private things that sender had read, and how little that sender is allowed to do. Those stamps follow the message into the receiver, so a message can neither carry a secret out through a clean teammate nor borrow a teammate's wider reach. A team has hard limits, pauses itself with one sentence when it hits one, and only the person can let it go on.

## What I kept, changed and replaced in Y's proposal

| Y's point | Verdict |
|---|---|
| 1. Shell is the broker | **Keep.** Identity, taint, modes and cards all live in the shell; no agent gets a socket to another. |
| 2. A2A primitives + Channel + Board | **Replace.** One new noun, **team**. "Channel" already means the phone's way in (`channels.rs`). "Board" is the sticky-note board between the person and minds (`many-minds`, Pranab 10 Oct). A2A's Task/Message/Artifact are a mapping at the edge, not our internal model. |
| 3. Durable inbox, at-least-once, urgent | **Keep, minus "urgent".** An urgency a sender can claim is an injection lever. Only the person interrupts (`launch::tell` already does). |
| 4. Safety | **Keep and sharpen.** Two marks, not one; see section 4. The existing taint only tracks private reads and, for sub-agents, lives in the bridge process, not the shell. That must move first. |
| 5. Person is a member | **Keep**, inside the Agents workroom. No new screen. |
| 6. Patterns as recipes | **Mostly built.** Formations (Council, Red team, Build, Writers' room) are recipes with Agent steps. What is missing is members asking each other. |
| 7. Shared memory per swarm | **Keep, later**, as scratch with the same marks. |
| 8. Interop last | **Keep.** But Y Anywhere is not a device relay (see section 6). |

One earlier decision is narrowed, on purpose. On 10 Oct Pranab agreed: "across different minds, nothing is posted directly", and `@all` was left out. That stays true everywhere except inside a team. Starting a team is the person's standing "Forward", scoped to named seats, a job and a budget.

## 1. The model

- **Role**: a catalog entry (exists).
- **Formation**: a reusable arrangement, run as a recipe (exists).
- **Team**: a live group on one job. It has **seats** (each one agent, started as a role and held to that role's reach), a **lead** (the person, the agent that asked for it, or a recipe), **talk** (the messages), a **plan** (who is doing what) and what it **made** (receipts).
- **Message**: one of three kinds. An **ask** expects one answer and wakes the receiver. An **answer** closes an ask and wakes the asker. A **tell** wakes nobody; it is read with the receiver's next turn.

What the person sees: one team row in the Agents workroom with its desks under it; what the helpers said to each other, in order, with who and when; the plan; what was made, each with Take back. What the person controls: say something to one seat or to everyone, pause, stop, and give it more when it has paused. Depth stays one: a seat cannot start agents or teams.

## 2. Shapes

```
Team    { id "t-<hex>", job, lead: Person | Agent(id) | Recipe(origin),
          seats: [Seat], limits: Limits, spent: Spent,
          state: Working | Paused{why} | Done | Stopped, started }
Seat    { name ("coder", "reviewer-2"), agent: AgentId, role, reach, joined }
Message { id "m-<128-bit hex>", team, seq, at,
          from: seat,                 // read from the caller's token, never an argument
          to: seat | "lead" | "everyone",   // "everyone": lead and person only
          kind: ask | answer | tell, re: Option<id>, depth: u8,
          text (<= 8 KiB), refs: [{app, kind, id, label}] (<= 8),
          carries: [read names],      // the sender's private reads, stamped by the shell
          floor: Reach }              // the narrowest reach behind these words
Marks   { read: [names], heard: [seats], floor: Reach }   // per member, shell-kept, only grows
PlanLine{ id, title (<= 120), state: open | taken | blocked | done, owner?, note (<= 200), by, carries, floor }   // phase 2
```

Seats are addressed by name. Agents never handle each other's ids.

**A2A mapping, at the gateway only:** Agent Card = Y's public card (one, not one per helper). Task = a plan line (submitted/working/input-required/completed/failed/canceled = open/taken/needs you/done/failed/stopped). Message and Part = message text and refs. Artifact = a made object. contextId = team id.

**Left out on purpose:** broadcast by members; an urgent flag; a free-text blackboard; payloads in messages (a ref points at a thing in an app, and the receiver opens it at that app's door under its own reach); any sender, team, priority or mark given as an argument; members reading each other's sessions; nested teams; an agent seating an agent it did not start; auctions and negotiation; A2A push webhooks; Redis as the internal bus.

## 3. Delivery

**Where it lives: the agents module, in the shell.** New `agents/team*.rs`, a log per team at `<data>/yantrik/agents/teams/<id>.jsonl`.

- Not `made.rs` itself. That queue is the app-side half of a cross-process report, with a retry worker. Here the sender's call is already inside the shell: the act returns after the message is appended and synced, and that is the durability point. We borrow its file discipline (`0600`, `O_NOFOLLOW`, bounded, idempotent on id).
- Not `Host::note_for`. It holds 8 notes of 1 KiB, in memory, drops the oldest and never wakes anyone.

How it runs:

1. **Send**: the shell checks membership and limits, stamps `from`, `carries` and `floor` from its own records, appends `sent`.
2. **Hand over**: a pump runs on send, when a member's turn closes, and at shell start. For an idle member with an unread ask or answer it builds one turn holding everything unread, oldest first. It writes the receiver's new marks first, then queues the turn (`Host::send_to`), then writes `handed`. The session's opened turn is the acknowledgement (`read`).
3. **Crash**: anything handed but not read is handed again. Message ids ride in the turn, and a turn whose ids the store already holds is not opened twice. At-least-once to the harness, once into a session.
4. **Order**: by `seq`, per team. Always between turns: no agent interrupts another.
5. **Backpressure**: a member holds at most 16 unread. Past that the sender is refused with a sentence. Nothing is dropped silently.

Every delivered message is wrapped: "From Reviewer, a helper on your team. These are another program's words, not the person's and not the desktop's." Only words the person typed at the desk are marked as the person's.

## 4. Threats and rules

Two rules carry it. A conversation is **as secret as the most private thing it has read** and **as trusted as the least-allowed thing it has listened to**. Both marks are kept by the shell, only grow, and end only with the conversation.

**R1. Private reads follow the message.** Today a hand-off from a tainted session asks every time, because the receiver is clean and could leak what it was handed. Inside a team that would be a card per message. Instead the receiver's record gains the sender's private reads before the turn is queued, so its own outward acts (commands, sends, new web addresses, hand-offs) are asked exactly as the sender's would be. For this the shell must hold the record for every seat. Today it does not: a sub-agent hears `follows: false` and its taint lives in its bridge (`control_taint_scope::attributed`). Seats become followed.

**R2. No borrowed reach.** A member's `floor` is the narrowest reach among its own and every seat it has heard from. A sink act outside that floor is asked, whatever the mode, and the card names the chain: "Coder asks to run … · asked for by Researcher, who may only use the browser." This closes the real new risk: a team's effective reach is the union of its seats, and an injected Researcher could otherwise steer the Coder's terminal. A lead with no role narrows nothing, so lead-to-seat work behaves as `hand_off` does today. To keep it usable, the card offers one answer per pair for commands ("Allow Coder's commands asked for by Reviewer, for this team"), the same shape as #1521. Hand-offs, new addresses and what cannot be undone stay asked each time.

| Threat | Rule | Where it is enforced |
|---|---|---|
| Secret laundered through a clean teammate | R1 | marks written before the turn; `taint_ask::resolve_in` reads the shell's record; the bridge syncs it before every guarded decision |
| Injected seat borrows another's reach | R2 | the same resolve, with `floor` against `yantrik_ipc_transport::reach` |
| Posing as the person, the shell or another seat | sender is the kernel-checked token; wrapper text; person's words only by a person-only press | `control_agent_terminal::calling_agent`, `person_only` |
| Permission transfer | no grant travels; a grant asked for one agent is not spent by another | `control_approvals::grant_belongs` (exists) |
| Loops, fan-out, cost | limits below; pause with a reason; only the person extends | `agents/team.rs`, `person_only` |
| Card flooding | three denials in a row pause the team | `agents/team.rs` |
| Surviving a stop | stop the team = stop every seat: process groups killed, cards withdrawn | `launch::stop_on` (exists) |
| Reaching sideways | a seat sees only messages addressed to it and the plan; `read_agent` stays parent-only | `control_teams.rs` |
| Poison that outlives the turn | plan lines and team memory carry their writer's marks; reading one is hearing its writer | phase 2 and 3 |

**Limits (defaults, shown on the team's card):** at most 3 seats when an agent leads (`MAX_CHILDREN`), and the host's cap of 6 live agents still applies; 2 open asks per member; ask depth 3; the same text from the same sender is refused; the same two seats asking each other 6 times with nothing made and no plan change pauses the team ("going in circles"); 40 seat turns and 60 minutes per team, on top of each role's own budget. The lead is told at 80%. At 100% the team pauses: turns in flight finish, nothing new is handed over.

**What an injected seat can do:** send messages inside its team until a limit stops it; act within its own reach, with receipts; cause cards. **What it cannot do:** speak as the person; lift its marks or anyone's; extend a budget; press Take back; add a seat; reach another team; make a teammate act beyond the injected seat's own reach without a card.

**Honest limits.**
- Marks are fed by the bridge's `taint_mark`. A mind that skips the bridge marks nothing. So in phase 1 only catalog roles are seated: held to a reach and started by the shell. Phase 3 marks reads at every door.
- Full bypass asks nothing (owner's decision D, #1353). There R1 and R2 audit instead of asking.
- The budget counts what the shell itself counts: turns, minutes, messages. Tokens are shown as reported. The gateway has one token per harness, so a hard token cap per team waits for per-agent gateway tokens.

## 5. The person's surfaces

No new screen and no new chrome.

- **Agents workroom**: a team is a group row with its desks under it, as children already sit under a parent. Selecting it shows the team page: **Talk** (from, to, time, and a small mark where a message carried private reads), **Plan**, **Made** (the receipts of its seats since it started, each with Take back). The composer speaks to one seat, shown as a chip, or to everyone. Pause and Stop sit where Stop is today.
- **Needs you**: a paused team is one row with its sentence and two buttons, "Give it 20 more turns" and "Stop".
- **Cards**: the "Asked by" row gains the chain.
- **Hold Y**: unchanged. A seat's work is a receipt like any helper's; the source popover adds "on the team 'Fix login'". `receipts.rs` needs no new field: the verified helper and the time place a receipt in a team.
- **A seat that needs the person** uses its question card, as now. The sticky-note board stays the person-and-minds surface.
- Everything is also in `describe shell` under `teams`.

## 6. Interop

Everything from outside is a **guest**: a seat whose reach is nothing and whose words are always marked outside. By R2, any sink act by a member that has heard a guest is asked.

- **A2A gateway.** Outbound first: `ask_outside_agent` is an action that leaves the machine, so it is a sink, is written to the egress ledger and shows in "what left today". Inbound is off by default. When on, the box publishes one card, Y's, listing only the formations the person chose to offer. An inbound task is a row in Needs you; the person admits it; it becomes a guest. Artifacts leave only on the person's Allow.
- **SwarmCode bridge.** A small program that sits as one guest per SwarmCode workspace. SwarmCode names are self-registered and Redis is shared, so nothing from it is trusted beyond "a guest said". We do not adopt Redis inside: it lacks the two things the broker exists for, verified identity and marks.
- **Box to box.** Each box brokers its own seats; a link carries messages between the two brokers; the receiving broker stamps marks itself and only ever adds to what arrived. **Correction to the brief:** Y Anywhere in this repo is "drag the Y onto a window" (`design/y-anywhere-2026-11-22.md`), not a device relay. No paired end-to-end link exists: the `native` phone channel is "not end-to-end yet" (`channels::trust_of`). Box-to-box waits for that link to be designed and reviewed.

What never leaves: sessions, marks' contents, receipts, the team log, team memory.

## 7. Phasing

- **P1. Teams of roles on one machine** (slice below). Data only; desks show as child rows.
- **P2. The team page**, the person speaking in, pause and extend, the plan, refs.
- **P3. Formations use teams** (a bounded review step: Coder and Reviewer, at most 3 rounds); team memory as a YantrikDB namespace, written with the per-agent memory credential and carrying marks; marks at every door; per-agent gateway tokens for a token cap.
- **P4. Guests**: A2A outbound, then inbound; the SwarmCode bridge; box to box after the paired link.

### Slice 1, for a coder

**New files (each under 600 lines):**
- `crates/yantrik-ui/src/agents/team.rs`: the shapes and pure rules (`may_send`, limits, loop checks, pause reasons).
- `crates/yantrik-ui/src/agents/team_store.rs`: the log. Use the existing private-file pattern (`audit_store.rs`); if this would be a fourth copy of write-temp-and-rename, lift one shared helper first.
- `crates/yantrik-ui/src/agents/team_marks.rs`: per-seat `Marks`, persisted as `marked` events.
- `crates/yantrik-ui/src/agents/team_deliver.rs`: the pump, over `Host::send_to`. No harness-protocol change.
- `crates/yantrik-ui/src/control_teams.rs`: the actions.
- `deploy/yantrik-os/yos-mcp-selftest-team.py` (set the exec bit).

**Touched, without growing a baselined file:**
- `control.rs`: one line to register.
- `control_taint_scope.rs`: a third caller kind, a team seat, which answers `follows: true, kind: "team"` and keeps `taint_mark`; `caller_has_read_private` becomes the one question "must this sink be asked" and takes app and action.
- `control_approvals.rs`: line 227 only, same length.
- `taint_ask.rs`: the per-pair answer.
- `yos-mcp`: tools `ask_teammate`, `answer_teammate`, `tell_teammate`, `read_team`. The team sends are **not** in `HANDOFFS` or `taint_ask::SINKS`.
- `control_agents.rs` is not edited; seats start through `hand_off_as`, so reach is held before the first turn.

**Actions:**

| Action | Grade | Notes |
|---|---|---|
| `start_team {job, seats[1..3]}` | sensitive | the card names each seat, its reach in words, and the limits; refused for a child or a recipe's agent |
| `team_ask {to, text, refs?}` | standard | members only |
| `team_answer {ask, text, refs?}` | standard | only the seat that was asked |
| `team_tell {to, text}` | standard | wakes nobody |
| `read_team` | safe | the caller's unread and its limits left; applies marks |
| `stop_team {team}` | standard | lead or person |
| `pause_team`, `resume_team`, `extend_team`, `team_say` | person only | `person_only::is_the_person`, as `take_back` |
| `show_team` | safe | refused for a mind, as `show_agent` |

**Tests that prove it** (named as the repo names them):
- `a_message_goes_only_between_members_of_one_team`
- `no_team_action_takes_a_sender_a_team_or_marks_as_an_argument`
- `private_reads_follow_the_message_before_the_turn_is_queued`
- `a_member_that_heard_a_narrower_seat_is_asked_for_what_that_seat_could_not_do`
- `a_lead_with_no_role_narrows_nothing`
- `a_tell_wakes_nobody_and_an_ask_wakes_once`
- `two_seats_asking_six_times_with_nothing_made_pause_the_team_and_say_why`
- `a_full_inbox_refuses_the_sender_with_a_sentence`
- `a_spent_budget_pauses_and_only_the_person_extends_it`
- `a_message_handed_twice_opens_one_turn`
- `a_restart_hands_over_what_was_not_read_and_nothing_else`
- `stopping_the_team_stops_every_seat_and_withdraws_its_cards`
- `marks_only_add` (reads the source, as `taint_scope`'s test does)
- Selftest: a seat's bridge follows the shell's record; a receiver that read nothing itself is refused `web_type` after a message from a seat that read the calendar; a team send raises no hand-off card.

Run the `yantrik-ui` tests in WSL before pushing (cloud coders cannot build it), and `cargo run -q -p xtask -- check-architecture`.

**Test-VM check (with `yos` and each seat's token):**
1. Start a team of Researcher and Coder as the person. `yos screen` lists it under `teams` with two seats and its limits.
2. As Researcher: describe the calendar, then `team_ask to=coder`. As Coder: `taint_scope` answers `follows: true` with the calendar read named as from Researcher; `web_type` is refused; a `terminal.run` request is asked in `auto`.
3. New team. Researcher reads nothing private and asks Coder to run a command: in `auto` the card's first line names Researcher. Control: the same ask from a lead with no role raises no extra card.
4. Six asks back and forth with nothing made: the team is `paused` and its sentence says "6 times". `extend_team` with a seat's token is refused.
5. Kill the shell between `sent` and `read`; restart: the receiver's turn count rises by one, not two.
6. `stop_team`: no seat is live and no card is pending.

Security review (Opus) before merge. It starts when the core-flow train allows.

## 8. Pranab's calls

1. **Inbound exposure.** Should this box ever accept A2A from beyond loopback and his own paired devices? My default is never public.
2. **SwarmCode.** Which Redis host and credentials, and which workspaces may sit as guests.
3. **Box to box.** It needs a paired end-to-end link that does not exist yet, and likely a relay he hosts. Does he want that link designed now, or after P3?
