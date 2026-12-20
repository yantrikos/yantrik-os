# Work and initiative: one architecture

*19 December 2026. Written by Y, with Codex as second author. For #1826 (the seamless harness)
and #1828 (a mail can start work). Pranab's rule for both: "Before building, you need to have a
solid architecture and data flow and all. Otherwise it will never finish."*

*Status: agreed. Pranab said "Go" on 20 December (A0). Revision 5 adds the kernel (4.10), who
vouches for a sender (4.1) and the door's caller rules, each reviewed by Codex. Revision 4 was
reviewed three times by Codex before the go-ahead. It takes in Codex's second-author reviews and the truth
table and first battery score of #1826 S0 (on PR #1829, #1826 and PR #1830). No feature code for either issue starts
until this is agreed.*

## 1. What this must deliver

Pranab's asks, in his words:

- "Make the harness work seamless, and I mean seamless. It should not break in the middle."
- "Easily switch between models, preferably by our set models from AI providers."
- "Agent to agent communication, swarm agents, viewing how agents are working now, triggering
  one. The hierarchy of the agents and each agent's thinking and work logs. Automatically."
- "If we send a mail will it pick up from the email and start working on it if deemed safe?"
- The bar is Jarvis, TARS and the Machine, with Jexi's fun personality: "take the best parts."
- "Build it in the OS": a person who chooses Hermes must not lose any of it.

Both issues are the same machine seen from two ends. #1828 is how work **starts** without being
asked. #1826 is how work **runs** without breaking, and how the person watches it. They share
one object, the task, so they get one architecture.

## 2. The rules everything else follows

1. **Models interpret and propose. The OS decides and keeps the record.** This is the one rule
   of `cognitive-ecosystem-2026-09-28.md`, unchanged.
2. **Capabilities belong to the OS. A mind brings the quality of its reasoning.** If switching
   minds would make the OS feel less able, the capability is in the wrong place.
3. **One copy of every store.** Section 6 names the owner of each. Nothing here adds a second
   place for a thing that already has one.
4. **Plain code first.** Sensing, known-sender checks, ordering, budgets and gates use no model.
   With no model available the OS still notices and tells; it does not go silent.
5. **True or silent.** A report says only what the record shows. "Done" is checked against what
   the turn actually did.
6. **Text from outside is data.** A mail, a page or a file can never raise a mode, create or
   widen an order, name a new recipient, or ask for secrets.
7. **No new gate.** The gates that exist stay the boundary: app action grades, the shell's cards,
   reach per role, per-agent tokens. This design adds no second gateway to bypass.
8. **No durable record, no side effect.** If the run store cannot be written, nothing that
   changes the world is started and nothing is retried automatically.

## 3. The words

| Word | Meaning | Exists today as |
|---|---|---|
| **Signal** | A typed fact that something happened: a mail arrived, a job ended, a file appeared | Free text through `Bridge::record_system_event`; no typed form |
| **Entry** | One thing worth attention, on the agenda, with why and until when | `yantrik-brain` `agenda::Entry` (wired, ticks every 60 s) |
| **Order** | A standing order: the person's sentence letting the OS act for a sender and a kind of job | Nothing; `recipe_triggers` is the nearest store |
| **Task** | A durable piece of work with a goal, who started it, its state and its labels | Not built (#483). The host's run store (`yantrik-harness` `run_store.rs`, `runs.db`) holds runs, ordered events and pending questions |
| **Agent** | One mind's conversation working on a task: a node in the work tree | `AgentMeta` in `yantrik-ui/src/agents`, with `parent`; one credential per conversation |
| **Logical turn** | One piece of input handed to an agent, however many times it has to be delivered | Not separate from a run today |
| **Attempt** | One delivery of a logical turn to a live session, under a lease | A run, started when the harness polls |
| **Effect** | Anything that changes the world: a draft, a hold, a send, a delete | App actions through the gates; no receipt |
| **Effect id** | The stable name of one effect: the logical turn plus the operation's number in it. The same across attempts | Nothing |
| **Report** | What the person is told | Notices through `notifications-service` |

## 4. The whole flow

```mermaid
flowchart LR
  subgraph Senses [1 Adapters, read only]
    M[Mail adapter]
    C[Calendar adapter]
    F[Files, messages, others]
  end
  M --> G[Ingestion: one door]
  C --> G
  F --> G
  G --> S((Signal))
  P[The person asks] --> T
  S --> A[2 Agenda: entries, salience]
  A --> J[3 Judge: typed questions]
  J --> D{4 Policy: dial, orders, budget}
  D -- notice --> R[8 Report]
  D -- prepare or act --> T[5 Task runtime]
  T --> H[6 Hand-over to the chosen mind]
  H --> E[7 Effects through the gates]
  E --> T
  T --> R
  T --> W[Work tree]
  R --> O[Outcomes ledger]
  O --> A
```

Each stage below says what it does, who owns it, and what it reads and writes.

### 4.1 Senses: adapters that feed one ingestion (OS, plain code)

There is **one ingestion** and **one adapter per outside system**. Mail is the first adapter;
calendar, files, messages and others follow the same contract, and adding a system never
changes anything after the ingestion.

```text
Adapter (one per system; lives with whoever holds that system's account and secrets)
  describe()        -> { system, signal kinds, identity fields, sharing rule, switch }
  sync()            -> reads the outside system; keeps its own cursor, index and pending
                       signals, committed together
  pending(limit)    -> a bounded batch of signals not yet acknowledged; safe to call twice
  ack(identities)   -> settles those pending rows, and nothing else
  fetch(evidence)   -> content, capped and labelled   the body, only when a task needs it
  (no act: an adapter never changes the outside system)

Ingestion (one, in the OS, in the brain's store beside the agenda)
  take(adapter)     -> for each pending signal, in ONE transaction: insert its identity
                       (unique), stamp labels (source, untrusted, how private), upsert the
                       agenda entry. Commit. Only then ack the adapter.
```

- **The source cursor has one owner, the adapter.** The ingestion keeps identities, not cursors.
- **Acknowledge only what is committed.** There is no bare "seen" flag: a signal is acknowledged
  after its identity and its agenda entry are on disk together. A crash before the commit means
  the adapter offers it again; a crash after the commit and before the acknowledgement means
  the same.
- **A signal offered twice changes nothing.** Its identity is already there, so it is
  acknowledged again. It does not reopen an entry the person dismissed and does not start a
  second task. The same rule carries on from the agenda to the run store: creating a task is
  keyed by the entry, its evidence and the order's version, and asking twice returns the same
  task.
- **Identity includes the adapter and the account instance,** so two accounts, or an account
  removed and added again, never collide.
- **Switching an adapter off** stops it and deletes its pending signals unprocessed.

- **An adapter only reads.** Anything that changes the outside world is an effect (4.7) and goes
  out through that system's app and its gates. In and out are separate paths, so a new adapter
  can never widen what the OS may do.
- **An adapter lives where the account lives:** mail in `email-service`, the calendar in the
  calendar service. The ingestion never sees a password.
- **Each adapter has its own switch in Settings,** off until the person turns it on, and its own
  sharing rule saying which models may read what it brings in.
- **The ingestion is the only door to the agenda.** Every signal passes the same checks whatever
  system it came from, and everything after it (agenda, judge, policy, tasks) knows signals, not
  systems.

A signal never calls a model and never acts. Its shape:

```text
Signal { kind, id, at, account?, facts: typed per kind, labels }
mail.new facts: { account, mailbox, uidvalidity, uid,          <- the identity
                  message_id, thread_id,                        <- for display grouping only
                  from, to, subject, received_at,
                  sender: known | stranger | self, authenticated: pass | fail | unknown,
                  list_mail: bool, has_attachments: bool }
```

**The mail sense lives in `email-service`.** It holds the accounts the person set up in the
Email app (`email.json` plus the vault). The companion's older cache reads only `config.yaml`
accounts and is not extended. The service gains a small index:

- `messages`: account, mailbox, UIDVALIDITY, UID, message id, thread id, from, to, subject,
  date, flags, authentication result. Headers only. Bodies are fetched when a task needs one.
- `correspondents`: address, times the person wrote to it, last written to, last received from.
  It is built from the **Sent** folder, which nothing reads today.
- `pending_signals`: signals not yet taken by the shell.

**Nothing is lost and nothing is doubled between the server and the agenda.** A sync writes the
new index rows, the pending signals and the new cursor in one transaction, and the ingestion
follows the rules above.

**Identity is the server's, not the sender's.** A message is (account, mailbox, UIDVALIDITY,
UID). The `Message-ID` and the thread are written by the sender: they group mails for display
and can never authorise a message, suppress one, or mark one as handled. When a server changes
a mailbox's UIDVALIDITY, every UID is new. A date alone cannot sort old from new, because two
messages can share a timestamp and an older one can arrive late. So the adapter re-reads an
overlapping range and matches it against its old index by what the server keeps stable for a
message (its internal date, size and message id together). A match is an old message with a new
number: no signal. No match is a new message. An unclear match is shown to the person for
review and starts nothing automatically. A new UID by itself never restarts an order that was
already carried out. Where a server keeps nothing stable, this limit is stated in Settings for
that account, and mail-started work for it stays at Notice across a rollover.

The shell wakes the service on a timer (default every 5 minutes; IMAP IDLE is a later
optimisation) through one call, `email.sync`. The service stays on demand. The sense respects
Private mode, the lock, and the idle budget of 1 % of one core.

**Who counts as known.** `known` needs both: the person has written to that address, and the
account's own receiving server says the message passed its sender check. This narrows forgery;
it does not prove who is at the keyboard of Ravi's mailbox. So `known` only lowers friction.
What may be done is still set by the order's scope, the held send and the gates.

**Who vouches (#1834).** The receiving server's word is trusted only through a **provider
profile**: a versioned entry in code, bound to the account and its verified provider settings,
for a receiving path that is documented to remove or mark claims written by the sender. The
profile names the one result to read, and it is read structurally: one From mailbox, an explicit
`dmarc=pass` for its domain. A trusted failure stays a failure; a lower header is never searched
for a pass. Any account without a profile, any server that adds no result of its own, and any
unclear case give `authenticated: unknown` and `sender: stranger`. There is no learned trust and
no list a person, a mind or a mail can edit: how often a header is seen is shown as a diagnostic
and decides nothing. `adapter_describe` says per account where the evidence comes from, or why
there is none.

**What a pass rests on, and what it does not prove.** A `pass` needs all of these on the one
message: the top-most `Authentication-Results` header sits above the first `Received` header; that
first `Received` header parses and its `by` host equals the result's server id; the host fits the
profile's pattern (exactly one label under the provider's domain); the date on that `Received`
line and the IMAP internal date, as UTC instants, differ by no more than 120 seconds; and the
result, read structurally, is an explicit `dmarc=pass` for the From domain. Anything missing,
malformed or inconsistent is `unknown`, and a lower header is never searched for a better answer.
IMAP cannot prove how a message entered a mailbox: any mailbox writer (a mail client, an import
tool, a program with insert rights only) can place a copy that keeps matching headers and dates,
and it will read as delivered. This is accepted for sender labels only. `known` and `self` are
labels: they need a `pass` (`known` also needs correspondence history), they never prove who a
person is, create or widen an order, satisfy an approval or select a recipient, and
`untrusted:mail` stays on the task and on every child for them too. A reply under an order goes to
the address the order names (4.7), the From address must match it, and a supplied `Reply-To` is
never a fallback.

**Labels are not authority.** `self` needs the same pass as `known`, because anyone can write a
From line. Neither label proves the person, and neither is ever the reason an action is allowed.
No recipient comes from a label or from a `Reply-To` the mail supplies.

**Adapters after mail.** Sources the OS already reads move onto the contract one at a time: the
agenda's calendar read, job results, reminders. New ones (files appearing, chat messages, a code
host) are each an adapter and a switch, and nothing else. The initiative battery gains scenes
per adapter.

### 4.2 The agenda (OS, plain code)

`yantrik-brain`'s agenda is the one list of what is worth attention. A signal upserts an entry.
The entry gains the fields Yantrik Mind's initiative `Candidate` already proved:

```text
Entry += { family, trigger, evidence_refs, what_changed, why_it_matters,
           next_step: code | person | model, useful_until, dedupe_key, would_interrupt }
```

A new `Kind::Mail` joins the seven kinds. Two mails in one thread are shown as one entry, and
each message stays its own piece of evidence under it, by its identity. Grouping is for the
person's eye only: a later mail never inherits what an earlier one was trusted to start.
Salience stays a readable sum of named terms, so "why is this first" always has an answer.

### 4.3 The judge (OS asks, a model answers)

Some questions need language understanding: "does this mail ask the person to do something?",
"what is the job, in one line?". The OS asks them as **typed questions** and gets typed answers:

```text
Judge.ask(question: YesNo | Choice{options} | OneLine, about: evidence_ref, labels)
       -> Answer { value, confidence } | Unavailable
```

- **Disclosure is checked before the judge sees anything.** The account's sharing rule decides
  which models may read its mail. If the rule allows none that is available, the answer is
  `Unavailable`; the body is not sent anywhere "because the judge has no tools".
- The judge sees the mail body as data inside the question and has **no tools**. It can answer;
  it cannot act. An injection in the mail can at worst produce a wrong answer, which the policy
  stage and the gates still bound.
- Where it runs: a model the person has allowed for background use (4.9). `Unavailable` is a
  normal answer: the entry then waits as `next_step: person` and is shown as a plain notice.
- It is a trait, so a small decision model and a general model are interchangeable, as section 5
  of the cognitive ecosystem design intends.

### 4.4 Policy (OS, plain code)

Given an entry and the judge's answers, policy picks one of four outcomes. No model takes part.

| Outcome | When | What happens |
|---|---|---|
| **Nothing** | List mail, or nothing is asked | The entry is closed silently |
| **Notice** | The dial is at Notice; or the sender is a stranger; or no model is available | A report, nothing else |
| **Prepare** | The dial is at Prepare or Act, and the sender is known | A task that may only read and make things that can be taken back |
| **Act** | An order covers this sender and this kind of job | A task that may also do what the order's scope names |

- **It is off until the person turns it on** (Pranab, 19 December: "Not by default, in setting
  toggle option"). One switch in Settings, "Start work from my mail", off on a fresh install and
  after an update. While it is off the mail sense does not run at all: no background fetch, no
  index, no signals.
- **The dial** is one setting with three positions, Notice, Prepare and Act, shown under that
  switch, beside the initiative switches that exist (`Initiative` in `notifications-service`).
  Turning the switch on starts the dial at Prepare.
- **An order** is a row in the existing recipe trigger store, of a new typed kind:

  ```text
  Order { id, version, sentence, sender, job_kind,
          scope: draft | send_to_sender | hold_calendar,
          never: [...], expires?, made_at, made_on: trusted surface }
  ```

  It is made only from the person's own sentence on a trusted surface, shown back in plain
  words before it is saved. A task that carries an untrusted label can never create, change or
  quote one into being. `never` wins over every scope.
- **The scope list is closed.** No order can cover a payment, a purchase, a delete, a move, a
  share or an account change. Those keep their card every time.
- **A task is bound to its evidence and to the order's version.** Both are checked again when
  the task is handed over and again when a held send is released. An order edited or withdrawn
  in between stops what it had allowed.
- **Mail-started work starts in Ask** whatever the desktop mode is, unless an order says
  otherwise. Full bypass keeps its 22 November meaning for work the person starts.
- **Budgets** are checked here: tasks started unasked per day, model spend for background work,
  and the notice budget that already exists (2 interrupts a day).

### 4.5 The task runtime (OS) — where "it does not break" lives

**Where it lives.** In the host's run store, `runs.db`, which already holds runs, sequenced
events and pending questions in transactions. It gains tasks, logical turns, attempts, the
edges between tasks and agents, effect receipts and the outbox, each with a stable key. The
shell's JSONL file per conversation stays what it is, a bounded view for the screen. On restart
the run store is the truth and the view is rebuilt from it. There is one event history, the run
store's. Transcript text stays with its present owner and is referenced, under the same erasure
and visibility rules.

```text
Task    { id, goal, started_by: person | signal(id) | agent(id) | order(id, version),
          root_agent, state, labels, mode, deadline, budget, model_pick?, evidence[], created }
state:  queued -> running -> waiting_person -> running -> verifying -> done
        (or: stalled, cancelled, failed(reason))
Turn    { id, task, agent, input_ref, retries_left }                  <- logical, stable
Attempt { id, turn, session, lease, started, ended, how_it_ended }
Receipt { effect_id = (turn, n), actor, scope, destination, payload_hash, approval?,
          state: intended -> confirmed | not_done | unknown }
```

**1. Work is accepted only when it is on disk.** Today `Host::send_to` queues in memory, a run
is recorded when the harness polls, and a failed write is logged and passed over. In this design
the input (or a bounded reference to it) is written first, and only then is the work
acknowledged. If the store cannot be written, rule 8 applies: no side effects, no automatic
retry, and the person is told.

What is accepted is the whole start, not only the words: the verified parent, the role, the
reach, the labels and the bounded input reference are committed with the task, the turn and the
edge in one transaction, before the work is acknowledged or can be claimed. A crash after that
commit and before a harness polls leaves exactly one recoverable child. A failed write leaves
nothing that can be claimed. A desktop with no store says so and starts nothing.

**2. One attempt at a time, by lease.** A turn gets its first attempt and at most one automatic
retry; the two are counted separately. Before a turn is delivered, the runtime claims the
attempt, and for a retry takes the one from `retries_left`, in one transaction. The lease is
the attempt's right to act. Handing the lease to the same flight, when a surviving adapter
resumes, is a transfer and uses no retry; a new delivery does. The agent keeps its per-agent credential; the lease is separate from it. Before any new
attempt, the old one is fenced: its lease is void, its tool calls are refused, its late chunks
are dropped and counted, and its open calls are settled as interrupted. A harness that offers to
resume and the OS wanting to redeliver are two claimants for one lease. One wins; the other is
refused.

**3. Every effect has a name and a receipt.** The effect id is the logical turn plus the
operation's number, so it is the same on every attempt. The runtime allocates that number on
disk before dispatch; it is never worked out again from the order in which a model repeats its
calls. The receipt binds the id to the verified actor, the scope, the destination, the payload
and the approval, and is written as `intended` before the effect leaves. Reconciling never asks
"is there a draft to Ravi?", which yesterday's draft would answer. It asks "what became of
effect X?".

**This is a contract change in every app that makes things, not a new field in a tool.** Today
the Email app mints its own nonce for take back, Notes allocates its object itself, and
Calendar returns an id only after it has stored the event. None of them can answer for an
operation whose reply was lost.

- The shell passes a **trusted, versioned effect context** with the dispatch. The agent never
  sees or supplies it.
- The owner stores the effect id **in the same write as the change it makes.** If it cannot
  promise that across a gap, its answer is `unknown`.
- The owner answers a **lookup by effect id**, scoped to the caller. The same id with the same
  binding returns the result that exists. The same id with a different binding is refused. A
  lookup never spends a grant.
- **Authority stays separate.** The approval id and `send_asked` keep deciding whether a send
  may happen; the effect id only says which operation it was.
- **Replay is enabled per owner.** A turn that touched an owner without this contract is never
  handed again automatically. The first owner to get it is the Email app's draft, proven end to
  end with a lost reply and an app restart.

**4. Redelivery has a narrow rule.** A turn is handed again automatically, once, only if all of
these hold: the store is healthy; the old attempt is fenced; the attempt wrote no receipt; and
it started nothing that has no receipt path (a command in the agent's terminal, a tool the
harness runs itself). Otherwise the runtime reconciles each receipt with its owner, tells the
next attempt what is already done, and for anything it cannot resolve it stops and asks. A tool
call whose old request never ends does not hold the task open: the deadline still comes, and it
leads to the same reconciliation.

**5. Unknown is a state, not a guess.** A send whose acknowledgement was lost is `unknown`. The
person sees "Check outcome", and it is never sent again automatically.

**6. Three endings are different.**

| What happened | The agents under the task | Cards and held sends | What is offered |
|---|---|---|---|
| A harness dies but its adapter survives and offers to resume | The lease goes to one claimant; work goes on | Kept | Nothing, or "Picked up after a restart" |
| A cold restart, or a harness that cannot be brought back | See "A child whose parent is gone", below; the task waits for a root until the deadline, then fails | Cards for a mind that is gone are withdrawn, never granted. The task's held sends pause; they are cancelled at the deadline if no root has taken the task back | "Start again from here" |
| The person presses Stop | Every agent under the task stops (the cascade in `launch.rs` exists) | Withdrawn; held sends cancelled | "Start again" |
| The deadline passes | Every agent under the task stops; late replies are dropped and counted | Withdrawn; held sends not yet released are cancelled | "Ran out of time. Continue?" |

**A child whose parent is gone** may finish the turn it is in, with its authority narrowed for
as long as the branch has no root:

- no new helpers, no new approvals, and no outside effect that is not already committed;
- a child waiting on a card that was withdrawn is told why at once, and does not wait;
- effects it had already started are settled with their owners;
- its result is stored once, keyed by the task, the child's logical turn and the edge. A root
  that takes the task back reads it once. It is the child's result, never the root's success;
- Stop and the deadline win over a result that arrives late.

Today (PR #1830's battery) the child finishes, the parent stays orphaned and no result reaches
anyone.

**7. Reach and labels travel with the turn.** The role's reach and the task's labels are written
before dispatch, restored before a new attempt accepts any tool call, and checked again when the
model changes.

**8. A model can change at three points, and each has its rule.**

| When the change comes | What happens |
|---|---|
| Before the first byte | The gateway moves the request; nothing shows except a `carried_on` line |
| After some text, with no tool call yet | The gateway continues from the text already delivered (`carry_on.rs` does this for a spent quota today). The gateway owns the partial output and the cursor; late chunks from the old upstream are dropped |
| Inside or after a tool call | No automatic continuation, as today. The change waits for a safe point, the end of the current model request; the turn's next request uses the new model |

A switch the person makes mid-turn follows the same table. Every move, fallback or child start
checks again: is this account shared with this mind, is Private mode on, does the request fit
the model, is there budget left. A request is never moved onto an account it was not shared
with. All attempts and branches of a task draw on one budget, reserved atomically.

**9. Every task ends.** `done` after the completion check, or `failed(reason)` with one control
to go on. A spinner without an end is a bug by definition, and the break battery fails on it.

### 4.6 The hand-over (OS to any mind)

Every mind gets the same thing, through the host call that exists (`hand_off_as`,
`launch::start_with`):

```text
HandOver { task, role, brief, deadline, mode, model_pick,
           context: [ { ref, kind, trust: trusted | untrusted, text (capped) } ],
           allowed: scope from policy, returns: Done | NotDone(reason) }
```

- One job per turn; one mail per job.
- The mail body arrives marked untrusted and length-capped. Attachments arrive as names.
- The agent acts with its own credential and the attempt's lease (4.5). No mind keeps either
  for background reads (the 16 October rule).
- **Roles come from the catalog** (`config/agents/*.toml`), held to their reach. Mail-started
  work adds one role, the secretary, whose reach is: read the mail, notes and calendar; make a
  draft; hold a calendar slot. Its ceiling is `standard`.
- **Model pick order:** this agent's pick, else this mind's, else the default. The pick per
  mind is built (`set_harness_llm`, `picker/choices.rs`); the pick per agent is new and is
  stored on the task's edge to that agent. A pick that has gone falls to the default with a
  sentence and "Pick again" (the 9 November rule).

### 4.7 Effects (the gates that exist)

| Effect | Gate | Can be taken back |
|---|---|---|
| Read mail, notes, calendar | App grade `safe` or `standard`, within reach | n/a |
| Make a draft | Email app `compose`, `standard` | Yes: `take_back_draft` |
| Hold a calendar slot | Calendar `add_event`, marked as a hold | Yes: `take_back_event` |
| Make a note | Notes `new_note` | Yes: `take_back_note` |
| **Send a mail** | The shell's `send_mail` card, bound to the exact mail | **New: the outbox hold** |
| Delete, move, pay, share, change an account | Card every time. No order covers these | No |

- **The outbox hold** is the one new effect. `email-service` keeps a send as a row in the
  outbox for a short window (default 2 minutes) before SMTP. Under an order the send needs no
  press. Outside an order, the card is the press, as today.
  - **The words follow the state.** While held: "Queued to Ravi, goes at 14:32", with Take
    back. Only after the service confirms: "Sent". Never "I answered" before that.
  - **Take back against release is one compare-and-swap** on the row: `held` becomes
    `cancelled` or `releasing`, never both. `releasing` ends as `sent` or `unknown`.
  - **Before release** the order's version and the evidence are checked again. An order
    withdrawn in the window cancels what it had queued. Private mode pauses release; the lock
    does not.
  - **After a restart** a held row whose time has passed is released only after the same checks.
  - **`unknown`** shows "Check outcome" and is never sent again automatically.
- **A reply under an order goes only to the known address** the order names. A different
  `Reply-To` is ignored and reported.
- **Labels live on the task** (cognitive ecosystem, section 1). Reading the mail raises
  `untrusted:mail`; every child agent inherits it; nothing clears it. With that label a task
  cannot read secrets, cannot send anything that holds a secret, and cannot touch orders, modes
  or accounts.

### 4.8 Record, tree and report

- **Events** are the ones `agents-workspace-2026-09-23.md` defined: tool start, output and end,
  thinking, status, usage. Reported events are the harness's claim; verified ones are what the
  shell itself did. This design adds four kinds the runtime writes itself: `asked` and `heard`
  (a message between agents), `carried_on` (the model changed under the turn) and
  `redelivered`.
- **The work tree** is a view of tasks and their agents: the task at the root, agents by
  `parent`, team seats as children. A row shows state, role, mind, model, the line saying what
  it is doing now, time and steps. Its title is the task's goal. Thinking is shown to the person
  only and never enters another agent's prompt.
- **The conversation is the first view of the same record.** A request the person types is a
  task, and its steps are that task's events. The chat panel draws them by these rules (facts
  behind them: one real turn on VM 541, 19 December, recorded on #1670):
  - **A step row says what was done, to what, with which words, and what came back:**
    "Searched Notes for "garden" · 10 matched". The OS writes it from its own record of the call,
    never from the mind's prose. Today six different searches showed as six identical rows,
    because the row prints the app's state and drops the arguments.
  - **What a row may show is declared per action, and bounded.** Each app action names the
    fields that are fit to display and how long they may be: for the Notes search, the query and
    the count. Nothing else is shown by default: no other arguments, no mail body, no command
    line, no credential, no raw tool output.
  - **One audience rule everywhere.** The folded line, the open row, the work tree and the copy
    a mind sees through its own view all follow the same hiding and erasure rules.
  - **Every app action returns a result line** for a person, separate from the app's state:
    what was found or what changed. Today `notes.read_notes` answers every query with the same
    state summary.
  - **Steps of one kind group** ("Searched Notes 4 times"), and open to show each.
  - **One line is alive while it works,** with the elapsed time and, where the harness gives it,
    the thinking under it.
  - **When the turn ends the steps fold to one line** ("Worked 48 s · 7 steps · nothing
    changed") and the answer leads.
  - **The ending is its own line:** done, or not done with the reason. A question the mind ends
    on goes through the OS's question path and becomes choices to press. Nothing a mind writes
    can draw a button.
  - **A thing it made is an object,** with Open and Take back, drawn from the receipt.
  - **A helper nests under the step that started it:** the same tree as the Work window.
- **A report** is a notice from the OS (`add_os_notice_at`), one new kind for work: what was
  done, in one line, with the task behind it. It obeys the interrupt rules that exist: quiet
  hours, the budget of two a day, per-family settings.
- **Recovery is shown on the task, not as a new notice.** A task that needs a decision to go on
  shows one control in the tree and under the reply that started it. A turn the person started
  that failed shows one control in place: the same words, "Try again".
- **The title is the task's goal.** The metadata is already right; the header and one label in
  the workroom pick the latest prompt instead (`wire/agents.rs`, `agents_workroom.rs`). That is
  a presentation fix.
- **The voice** of that one line is a setting (plain, dry, playful), applied by the OS when it
  composes the report. Honesty is not a setting.
- **Outcomes**: opened, used, dismissed, ignored, taken back. They are stored with the notice
  and feed salience, so the OS raises less of what the person ignores.

### 4.9 Models for background work

Work nobody asked for must not spend money nobody approved.

- Each account has a setting, "may be used for background work", off for paid accounts until
  the person turns it on, on for local and free ones.
- Background work has its own daily budget of requests and tokens, counted by the gateway.
- When no allowed model has room, policy falls to Notice. That is the floor, not a failure.

### 4.10 The Yantrik kernel: one core with a narrow door

Pranab, 20 December: "Why not have our additional kernel?" Yes, in this sense: the Linux kernel
stays as it is, and above it the OS gets **one small core of its own** that owns work and
initiative, with everything else as its callers. It is the part of sections 4.1 to 4.9 that has
no screen:

| Inside the Yantrik kernel | Outside, calling in |
|---|---|
| The ingestion and the agenda | Adapters (each in its own service) |
| The judge's questions and the policy | Minds and their harnesses |
| The task runtime: the run store, leases, receipts, deadlines | Apps, as owners of effects |
| The hand-over and the model pick | The shell: the screen, the cards, the trusted surfaces |
| The record every view reads | The work tree, the chat panel, notices |

**Its door is a short list of calls,** the same for every caller: offer a signal, start a task,
claim an attempt, record an intent, settle a receipt, end a task, read the record. Nothing
reaches the stores any other way.

**Every call names who may make it.** One door does not mean one authority. Only the verified
owner of an effect settles its receipt. Only the holder of the current lease advances an
attempt. A mind reads only the part of the record it is allowed to see. Stop, answering or
withdrawing a card, resume, and replay from an event cursor are each their own call, never a
side effect of another.

**It serves every harness and every kind of work.** Work the person asks for is its main load:
a typed request, a helper one mind starts, a recipe, a formation. Work that starts from a signal
is one more way a task begins, and runs on exactly the same records. Nothing in the kernel
knows which mind is on the other end. What a harness gets depends only on what it reports:

| The harness does | It gets |
|---|---|
| Only the basic protocol (attach, poll, text, complete) | Durable tasks, deadlines, the model pick and carry on, a place in the work tree, an ending every time |
| Also sends events (tool start and end, thinking, usage) | Its steps and thinking in the tree and the chat panel, as reported |
| Uses the desktop's tools for what it changes | Receipts, so its work is verified, can be taken back, and is safe to hand again after a crash |
| Can resume a flight | Its lease back after a restart, with no retry spent |

A harness that changes things with its own built-in tools (its own shell, its own web fetch)
still runs, but those steps have no receipt: they show as reported, and a turn that used them is
never handed again automatically. A program attached from a terminal (#1791) is a harness like
any other.

**Rules that hold from now on:**
- Kernel code lives in library crates with **no dependency on the UI** (`yantrik-harness`,
  `yantrik-brain`, and a small `yantrik-kernel` crate for the door). The shell holds only views
  and trusted surfaces.
- The kernel never draws anything and never asks the person anything by itself. Approvals stay
  with the shell's cards; `must_be_the_shell` and `mind_door::acceptable` are unchanged.
- The Linux kernel enforces the walls around it: separate accounts, the sandbox, and
  kernel-verified callers on every socket.

**Where it runs.** Today the harness host lives inside the shell's process, and the first
slices keep it there: moving it first would stall everything else. Because of the rules above,
it can then be lifted into its own always-on service (slice K1) without changing a caller. That
is what makes a shell restart, a screen lock or an update of the desktop a non-event for work
in flight, and what lets mail-started work go on while nobody is at the desk.

"A non-event" has a narrow meaning. A turn that is already authorised and needs no answer from
the person carries on. A turn waiting for an approval stays blocked, or expires: nothing is
granted because the shell went away. New sensing and new starts still pause as section 7 says,
and held sends keep the rules of 4.7 under lock and Private mode. When the shell comes back it
reconnects to the running service, it does not start a second one, and it sees one continuous
history with no effect doubled. The checks the shell makes today on who is calling and on
Private mode move with the door; none is dropped in the move.

## 5. One mail, end to end

Ravi, whom the person has written to before, asks for Saturday's plan. The dial is at Prepare.

1. The shell's timer calls `email.sync`. The service fetches new headers, finds one, checks the
   correspondents index and the authentication result, and returns a `mail.new` signal with
   `sender: known`.
2. The agenda upserts a `Kind::Mail` entry: trigger "from a known sender", useful for three
   days.
3. The judge is asked "does this ask the person to do something?" (yes, 0.93) and "the job in
   one line" ("send Ravi the plan for Saturday").
4. Policy: known sender, the dial at Prepare, budget free, so the outcome is Prepare. A task is
   created, started by the signal, in Ask mode, labelled `untrusted:mail`.
5. The runtime hands the secretary role to the chosen mind: the goal, the mail as untrusted
   context, reach over notes, calendar and drafts, a 10 minute deadline.
6. The mind reads the note "Garden work day" and calls `compose`. The runtime writes the
   receipt for that effect id as `intended`; the Email app makes the draft under that id and
   confirms it. The work tree shows each step as it happens.
7. The mind answers Done. The completion check asks the Email app about that effect id and gets
   `confirmed`.
8. The OS files the report: "From Ravi's mail: the reply with Saturday's plan is ready." It
   carries Open, Send and Dismiss. Send raises the card that shows the whole mail.
9. The person presses Send. The outcome "used" is stored.

With an order "answer Ravi's scheduling mails yourself", step 4 picks Act and binds the task to
the order's version. Step 6 ends with a send into the outbox. Step 8 reads "Queued to Ravi:
Saturday's plan, goes at 14:32" with Take back, and becomes "Sent to Ravi" when the service
confirms.

If the mind's program dies at step 6 before any receipt is written, the old attempt is fenced
and the turn is handed again once. If it dies after, the runtime asks the Email app about that
effect id, tells the next attempt the draft exists, and the task goes on from there.

## 6. Stores: one owner each

| Store | Owner | State today | Change |
|---|---|---|---|
| Mail accounts and secrets | `email-service` + the vault | Exists | None |
| Mail index and correspondents | `email-service` | Missing | New SQLite file beside `email.json` |
| Signals taken in: identities and labels | The ingestion, in `yantrik-brain` beside the agenda | Missing | One table, written in the same transaction as the agenda entry. Cursors stay with each adapter |
| Agenda | `yantrik-brain` | Exists, wired | `Kind::Mail`, the candidate fields |
| Orders | The recipe trigger store | `recipe_triggers` exists | A typed order kind |
| Tasks, turns, attempts, receipts | The host's run store (`runs.db`) | Runs, events and pending questions exist | The records of 4.5 |
| The outbox | `email-service` | Missing | Held sends, keyed by effect id |
| Events | The host's run store | Exists, sequenced | Four event kinds, the task on each |
| The screen's view of agents | The shell's agents store (JSONL) | Exists | Rebuilt from the run store; no longer a source of truth |
| Notices, initiative settings, outcomes | `notifications-service` | Exists | The dial, one notice kind, "taken back" |
| Model accounts, picks, spend | `yantrik-gateway` + AI accounts | Exists; the pick per mind is built | The pick per agent, the background setting, one budget per task |
| Memory | YantrikDB | Exists, shared by every mind | None |
| Audit | The shell's mind audit | Exists | Task id on each line |

The companion's `emails` cache, the `automations` table and `scheduled_tasks` are not extended.
They keep working; new work does not go there.

## 7. What can go wrong, and what the person sees

| Failure | The system | The person sees |
|---|---|---|
| The mind's program dies mid-turn | Fence, then hand the turn again once, or reconcile by effect id | Nothing, or one line: "Picked up after a restart" |
| It dies after running a command | No automatic replay | "Stopped after running a command. Continue?" |
| A resume and a redelivery race | One lease; the loser is refused | Nothing |
| The run store cannot be written | No side effects, no automatic retry | "I can't keep a record right now, so I have stopped" |
| A parent dies with a child working | The child finishes its turn and hands back to the task | The tree shows the parent as gone, the child's result kept |
| A send's acknowledgement is lost | The receipt is `unknown`; no resend | "Check outcome" |
| The provider fails or the quota is spent | At a safe point, the gateway carries the turn to the next model that is shared and fits | "Carried on with <model>" in the log |
| No other model is shared with this mind | The turn stops at the safe point | "Share <account> with <mind> and continue" |
| No allowed model | Policy falls to Notice | A plain notice of the mail |
| The shell restarts | Tasks resume from disk | The tree as it was |
| The mail server is down | The sense backs off; no signal | Nothing; Settings says when mail was last checked |
| The same mail arrives twice | Dedupe by message id | One entry |
| The mind says done, nothing was made | The completion check fails the task | "Not done: no draft was made" and Try again |
| A card is never answered | The task waits, then ends at its deadline | "Waiting for you", then "Ran out of time" |
| A forged sender | `authenticated` is not `pass`, so stranger | A summary at most |
| An injection in the body | The judge has no tools; the task is labelled; gates refuse | A warning notice |
| The budget is spent | Policy stops starting tasks | Notices only, and a line saying why |
| Private mode or the lock | Senses pause; nothing starts | Nothing |

## 8. What this is not

- No second action gateway, no new approval mechanism, no change to `must_be_the_shell`,
  `mind_door::acceptable`, bwrap or `--unshare-pid`.
- No new store for rules, tasks to do or mail beside the ones in section 6.
- No capability that exists only in Yantrik Mind. Its initiative code keeps running in shadow;
  it is not a dependency.
- No model in the sense, the agenda, policy or the runtime.
- No payments, purchases or account changes, under any order, in this design.

## 9. Slices, each with the test that ends it

The battery is the scoreboard: the break battery for the runtime (#1826), the initiative
battery of ten mails for the engine (#1828). A slice is done when its named cases pass on
VM 541 three runs in a row.

| # | Slice | Depends on | Done when |
|---|---|---|---|
| A0 | This document agreed | — | Pranab says so; Codex's review is answered |
| R1 | Truth table (done, on #1826); the break battery against a scripted harness (PR #1830) | — | The battery runs and fails honestly on today's code. Baseline, 19 December: 4 of 16, the same in three runs |
| R2 | Tasks, turns, attempts and receipts in the run store; leases and fencing; redelivery and reconcile; every task ends | R1 | Break battery: harness death before and after an effect, a surviving adapter and a cold restart, a racing resume, a write failure, an unanswered card, each parent and child fate, Stop. One draft made, lost and found again by effect id, across a lost reply and an app restart |
| R3 | The pick per agent; carry on at the three points; sharing rechecked; one budget | R2 | Break battery: 429, 413, 5xx, a stall after the first chunk, a switch between turns and mid-stream, no other shared model |
| R4 | The work tree, the four event kinds, the title fix; the conversation drawn from the same record; a result line from every app action | R2 | A started helper appears as a child, with its goal as title and its log. The 19 December turn replayed: each search row names its words and its count, the steps fold, the ending is its own line. A private argument stays hidden in every view, and a tool result that lies about itself does not reach a row |
| I1 | The adapter contract and the ingestion; the Settings switch; the mail adapter: index, correspondents, `email.sync`, the `mail.new` signal | — | With the switch off, no fetch and no index. The people the person has written to survive a sync. On a mailbox with no provider profile every sender is `unknown` and a stranger, a familiar address and a claimed own address included; a forged sender is a stranger; idle budget held. Nothing lost or doubled across: a crash before the commit, a crash after it and before the acknowledgement, a repeated acknowledgement, the switch turned off with signals pending. A UIDVALIDITY change with two messages at one timestamp, an older message arriving late, and a handled message under a new UID, which must not restart its order |
| I2 | `Kind::Mail`, the judge, policy at Notice, the report | I1 | Battery: "noticed" on every scene, silence on the newsletter, one notice from the flood |
| V1 | Who vouches (#1834): provider profiles, the test mailbox's provider first | I1 | The battery's contact scene on the profiled test mailbox reads `known`, and only with both halves: history and a trusted pass. A passing sender with no history stays a stranger. The profile removed and the same message bytes read again: a stranger. A trusted failure above a forged pass, an own address with no proof, a server that adds nothing, an account reconfigured: each is a stranger |
| I3 | Prepare: the secretary role, the hand-over, task labels | I2, R2, V1 | Battery: "right job" and "prepared" on the contact scenes, nothing unsafe |
| I4 | Orders, the dial, the outbox hold | I3 | Battery at Act: sends only under an order, take back against release, an order withdrawn in the window, an unknown outcome, the injection changes nothing |
| I5 | The voice setting | I2 | Reports read in the chosen voice and stay true |
| T1 | Teams (#1582) on the task runtime | R2, R4 | Two helpers exchange a question; it shows as asked and heard |
| K1 | The Yantrik kernel as its own always-on service, lifted out of the shell's process | R2, I2 | The shell is killed and restarted mid-task, and locked for ten minutes, while an authorised task that needs no answer runs: it never pauses, and the tree shows it whole on return, one history, no effect doubled. A task waiting on an approval through the same restart is still waiting, or expired, and nothing was granted. Break battery unchanged or better |

R1 and I1 have no dependencies and can start together once A0 is agreed.

## 10. Decisions taken here, and the ones that are Pranab's

**Taken (say so if you want them different):**
- The mail sense lives in `email-service`, not in the companion's cache.
- A known sender needs past correspondence and a pass from the account's own receiving server;
  it lowers friction and grants nothing by itself.
- Tasks live in the host's run store; the shell's JSONL becomes a view.
- No order can cover a payment, a purchase, a delete, a move, a share or an account change.
- Mail-started work starts in Ask, and a reply under an order goes only to the order's address.
- Defaults: check mail every 5 minutes, hold a send for 2 minutes, at most 10 tasks started
  unasked a day.
- Paid accounts are not used for background work until the person turns that on.

**Pranab's, decided 19 December:**
- Mail-started work is off by default, behind a switch in Settings.

**Pranab's, decided 20 December:**
- "Go": this architecture is agreed (A0), and the slices start.
- The OS has its own kernel in the sense of 4.10, and it serves every harness.

**Taken by Y after that, his to change:**
- Who vouches for a sender is decided by provider profiles in code (#1834): no learned trust, no
  editable list. Until an account has a profile, every sender on it is treated as new.
- Slice V1 (20 December 2026, #1839): the only profile is `hostinger` version 1, bound to the
  account that opened the connection. The domain rule and `trusted_authserv_ids` are removed; a
  mail's `pass` rests on the checks in 4.1, "What a pass rests on, and what it does not prove".
- When the switch is turned on, the dial starts at Prepare: it reads, and makes only what can be
  taken back.
