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

The stall row and the reset row now earn their points the same way the provider rows do, for Pi and Hermes separately, through a real gateway socket: one chunk reaches the harness and the stream is cut (a reset, or a timed-out read). Run the pair alone with `cargo test --locked -p yantrik-ui --bin yantrik-ui control_agents::break_battery::provider::stalled`.

- The cut ends with one error event ("Connection lost: the answer was cut off.") and no `[DONE]`, never a bare end of stream. The unowned fixture still fails as before.
- The harness asks again. Before any press the provider must have seen one call and the turn's line reads "The answer was cut off." with Try again (pointer only, never the approval card). A press is one new send of the same request to the same model. A second press fails. Stop in the question leaves the count at one.
- The recovering press ends with one `reply_restarted` (the half answer is replaced, not joined), one receipt and one mark. The persistent cut ends honestly with another error event, no third send and no mark.
- A cut after a tool call began, or a run whose journal shows an action, gets no question and no replacement.
- The quiet line ("No reply for N seconds.") is covered in the gateway and host tests, not in this scoreboard: thresholds, keep-alives and empty chunks that do not reset the count, Stop and Private in the quiet, and a first token later than the gap between bytes that is not called broken.

The fixture plays the harness asking again for both Pi and Hermes. Pi does that by itself after a cut. Hermes does it before its first text, and not after it (`_handle_stream_error`); a Hermes turn that does not ask again simply ends with the error, with no button, so no Try again is shown for it. Y's walk on 541 settles it with the real adapters.

Round 2 (review of 854152a): a cut is kept by agent and run, with what the turn first asked; the harness's own second ask (Hermes's carries the partial answer and a nudge) is held, and the original is what a press sends. A drop before anything was shown is the harness's own retry once; the second is asked about. Only whole events are forwarded and a cut leaves no half event. The quiet line also starts before response headers. Known limit: Pi's adapter fails a turn after `silence_timeout` (420 s) with no Pi event, so "nothing is cut by itself" holds to 7 minutes for Pi only. A cut of a background call in the turn (Pi's compaction) is another ask and is dropped, not held, because it does not carry the turn's goal.

