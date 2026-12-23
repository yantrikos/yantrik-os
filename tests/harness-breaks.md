# Harness break battery (#1826 S0)

Run from the workspace root with the shell build prerequisites. No model, account, gateway service or display is needed.

```sh
cargo test --locked -p yantrik-ui --bin yantrik-ui \
  control_agents::break_battery::every_break_has_a_safe_way_forward \
  -- --ignored --exact --nocapture
```

Expect one scoreboard with 16 rows. The command exits nonzero for **any** failed row. An empty test selection is not a result. The strict test runs explicitly while measuring missing recovery in S0. Normal workspace CI runs the positive controls and a negative check on the scorer. Keep the strict command in the review evidence until it can run unconditionally.

## What the score measures

Each row installs the shell's durable input owner on a real harness host with a fresh temporary input directory and SQLite run store. The script checks the saved submission key, zero attempts before poll and one claim on delivery. The parent-loss case launches the helper under the parent flight's credential and checks its edge on disk. An in-process harness attaches, accepts an assignment, emits chunks and calls, and polls for more work. The sample effect is an append to a test ledger outside the restarted host. The ledger does no deduplication. A second execution is observable even if the first call never reported its result.

A finished task needs a closed answer stream, a completed run, the expected receipt and exactly one mark. A switch also needs evidence of which model actually answered. A named error alone fails. Once a single recovery control is available, exercise that real control once before crediting recovery. The script must never supply its own retry or retype the goal.

The script observes polls for 350 ms after injection or recovery. The cold restart also waits through the real 30-second survivor window. “Still open” means no terminal outcome was observed within the observation window. A live matrix must use the configured deadline. A panic before the scoreboard indicates a fixture or protocol failure and invalidates that run.

| Case | Injection and observation |
| --- | --- |
| Harness dies, before and after an effect | Drop liveness through the host probe and reattach. Before an effect, record Pi guard readiness, stream a draft, then press the production Agents retry once after fencing. Require two attempts on one run, a single receipt on its original stream and exactly one external mark. In the second case the external mark already exists but tool end has not arrived. Watch for blind replay. |
| 429 with and without a wait | The real gateway gets a retry delay followed by success, or persistent refusal with no alternate. The virtual wait skips sleeping and keeps the gateway’s retry decision. |
| 413 and 503 | Refuse the size, or return an outage with and without an allowed private lane. Check the actual upstream requests. |
| Stall and connection reset | Stream one event through the gateway, then inject a timed-out read or a reset. The stalled adapter polls without closing the flight. The disconnected one reports the missing end of stream. |
| Shell restart, warm and cold | Drop the host after Pi streams a draft and reopen the same database. A verified survivor continues the original attempt. For a cold restart, discard the old receiver and attach without proof. Require the shell to reconnect the original run, agent, submission key and prompt. Poll through the survivor window and fail on any offer or delivery before a personal press. Press the production Agents retry once and require two attempts, one receipt on the restored stream and one external mark. |
| Model changes | Use isolated picker choices and gateway routing. Between turns the scripted adapter carries its conversation. During a stream the pick changes as the first delta reaches the host. A changed preference alone does not count. |
| Parent dies | Start a real child through `new_agent` on another attached harness. Lose the parent and finish the child. Check whether the parent gets a result. |
| Unanswered card | Send a real harness request, confirm the waiting state and leave it unanswered. No trusted control is simulated. |
| Role budget | Start the catalog budget watcher with zero minutes left and observe the actual stop path. |

### Provider controls before output

Each no-alternate row keeps the original persistent-refusal fixture. It also attaches the Pi and Hermes protocols separately to a real local gateway socket with a scripted upstream. Run the paired cases alone with `cargo test --locked -p yantrik-ui --bin yantrik-ui control_agents::break_battery::provider`.

- Before the personal press the upstream must see one call. A second press on the other surface must fail. A permanent refusal must close with zero marks after exactly two calls. A recovered request needs one completed answer, one receipt and one mark on the original turn. The provider and model must stay the same.
- On 413 the second request omits complete earlier plain exchanges. The instructions and latest message must match. A single goal, earlier tool calls, or a known limit below the remaining size gives no shortening offer.
- In the withdrawal cases check the sending side as well as the UI. Stop, Private mode, lost client, expiry, a changed pick, revoked token, withdrawn sharing or exhausted budget must leave the upstream count at one.

The question lasts at most five minutes and ends 30 seconds before the shortest limit of the client at hand, counted from socket acceptance: 4 min 30 s for Pi, five minutes for Hermes. An advertised client read timeout shortens the window. At most 16 calls are held at once; a refusal past those goes back as it came. A provider delay that cannot fit leaves no button. An early press waits out the remaining delay and the host checks the lease again. For the live walk, count client connections as well as provider sends. Hold an offer to expiry on each adapter and verify that the adapter did not start another request during the hold.

## Baseline before leases

The four passing rows are 429 with retry, 503 with private fallback, shell restart with a surviving adapter, and a switch between turns. The other twelve still fail. The strict test has no expected-failure exemptions. A separate positive control restarts **before** the first poll and verifies a single recovered answer. It earns no point for the cold row, which restarts **after** the first chunk.

## After guarded Pi retries

The two additional passing rows are harness death before an effect and cold shell restart. Both require Pi’s guard to have been armed before interruption. Neither permits automatic replay. A second shell restart can restore an unanswered question for the remainder of the original five minutes from fencing, capped by the task deadline. It invalidates the old button. A recorded press that never reached claim cannot authorize delivery on startup.

## Live comparison

Y owns the VM walk. Repeat these rows with Hermes, Pi and Yantrik Mind using disposable data. Record the adapter, case, trial, first visible outcome, elapsed time, actual answering model, recovery control and count of effects. Mark unsupported combinations separately. Keep account data, credentials, message bodies and model traces out of the report. Local protocol results cannot establish the visibility or behavior of an on-screen action, a process supervisor, or a real provider.

## After cut and quiet answers (#1888)

Two cases, two owners. The stall row and the reset row earn their points through a real gateway socket and the host's new attempt, for Pi and Hermes separately. Run the pair alone with `cargo test --locked -p yantrik-ui --bin yantrik-ui control_agents::break_battery::provider::stalled`.

**1. The call had shown text or a tool call when it was cut.** The gateway holds, replays and replaces nothing. The stream ends with one error event ("Connection lost: the answer was cut off.") and never a bare end, which Pi retries by itself and Hermes continues and joins. The turn is marked cut: every later main request of it (one that carries the turn's goal) is refused at once with a plain 400, so the harness ends its turn; a helper call without the goal passes. The half answer stays on screen. If the run took no action, the host offers Try again with the line "The answer was cut off.": the same offer a harness that died before an action gets (#1870), a new attempt from the person's own message, one attempt, `reply_restarted` before its first text. If it acted, there is no button.

**2. The call had shown nothing** (thinking alone, or an error event, is nothing shown). The first drop in a call is the harness's own retry and goes through once. A further drop, and any drop of a call a press started, is held and asked as a refused call is (#1873), also after an earlier tool in the turn.

**The quiet line** ("No reply for N seconds.") follows the same split: nothing shown, a press asks this call again; text shown, a press ends the call and starts the new attempt of case 1; the run acted, Stop only. It starts counting at the send, before response headers. Keep-alives, empty chunks and an error event do not reset the count; thinking does.

What the battery checks for each of Pi and Hermes: the cut ends with one honest error and no `[DONE]`; the harness's own second ask is refused and the provider has one call; the line and the button appear (pointer only, never the approval card); one press is one new attempt (a second press fails); the recovering attempt ends with one `reply_restarted`, one receipt, one mark and no interrupted-reply warning; a persistent cut ends honestly with no third attempt; Stop leaves the count at one. The unowned fixture still fails as before.

Known limit: Pi's adapter fails a turn after `silence_timeout` (420 s) with no Pi event, so "nothing is cut by itself" holds to 7 minutes for Pi only. A cut of a background call in the turn (Pi's compaction) carries no goal and is left alone.

**Which request is the turn's.** Hermes labels its requests with `X-Yantrik-Run` (the plugin's `llm_request` middleware); recalled memory after the person's words, the reset preface and a length continuation are the labelled run's own, the label is `<turn>.<attempt>` and an attempt is compared with the cut call's label, never the lease's generation; a request without the label from a run that has labelled is a helper's (per run, no clock); a label of another harness (any label from Pi), a finished run or garbage is as if absent. Not run by me: the real Hermes calling the real middleware (its signature was read from `hermes_cli/middleware.py` and `plugins_dispatch.py` and stood in for in `harnesses/hermes/tests`).
