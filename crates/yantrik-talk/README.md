# Listening after a spoken answer

`reduce(State, Event)` returns the next state and an ordered list of commands.
This crate does no I/O. The shell owns the press, the clock, sound, recognition,
the visible Stop control and dispatch to the mind. There is no persisted session.

## Caller contract

1. Keep one state per local interaction controller. Serialize events and
   commands. Use absolute milliseconds from a clock that counts suspend, such
   as Linux CLOCK_BOOTTIME. Stamp callbacks at delivery. Retain the original
   session and operation ids, even across cancellation. Send an End event on
   sleep and every invalidation, even if the condition will clear quickly.
2. Assign a fresh, strictly increasing, nonzero session only at a physical
   voice key press or a deliberate click on the chat microphone. Snapshot
   all gates there and on every event. Unknown conditions fail closed.
   Recently active means local keyboard or pointer activity within 15 minutes.
   Never synthesize a press for a restored message, control action, Telegram,
   notification, wake word, retry, read-again or queued speech.
3. Echo that generation at mind acceptance. Assign increasing turn numbers
   within the session. Reserve a playback token for the whole final answer.
   Only the last real, audible drain can complete it. Either the answer or
   its playback may finish first. Report partial, silent, skipped and failed
   outcomes explicitly. Piper may speak. Only Parakeet may supply words.
4. Apply Show before Open. Include Stop in every sign, handle Escape in
   every phase, and use the absolute listening deadline for the countdown.
   Arm replaces the current timer for the event's session. Echo that deadline
   in Timer. Service alarms independently of blocked audio and worker calls.
   Hide disarms the alarm. A session expires five minutes after the press
   or at acceptance of its tenth turn, including the pressed turn.
5. Move the permit once. Recheck `permits_open` against the current state
   and fresh gates immediately before touching the device. On rejection,
   deliver the gate change or cancellation. Never block the UI thread.
   Close cancels a pending open or closes exactly its logical stream. Close
   and Wipe must be idempotent. Report late opens with their original ids
   so their handles can be closed without touching the current stream.
6. Report Opened before the first Frame. Pass cumulative, exclusive sample
   counts from zero, with speech flagged on the first frame if applicable.
   After the 300 ms settling period and successful tone, the first frame
   has at most 500 ms to arrive. Its acceptance starts eight seconds.
   Keep the first sample. Speech has a separate 30 second watchdog. A
   Decode close freezes the accepted prefix before recognition. Wipe erases
   the audio for that stream, including worker copies. A failed recogniser
   ends the session. Empty text or less than 300 ms of clear speech can
   reopen once, only for the remaining window.
7. Classify whole-utterance dismissals externally and send PersonClosed
   for that device. For GiveWords, check `permits_delivery` with fresh
   gates at dispatch. Send exactly one ordinary unconfirmed spoken turn.
   No sure command, slash command, approval, attachment, vault answer or
   queued send can use this route. Echo its Device at the next Accepted.
   The reducer borrows the text only for this transition.

## Tests

Run `cargo test --locked -p yantrik-talk`. Each replay in `tests/replays`
uses one event per line (boot milliseconds, session, event, arguments).
Turn events include the turn and final playback ids. Stream events add
the attempt number, zero or one. A trailing `!gate` changes that snapshot.
Each `>` line expects exactly one command in order. Each `=` line checks
open requests/acknowledgements, deliveries, wipes, half-open sample ranges
and final sign, then starts a fresh replay.

The invariant test shuffles events with reproducible seeds across virtual
minutes and longer conversations. Set `TALK_REPLAY_BATCH` to a different
unsigned 32-bit integer to exercise another 128 seeds. These tests check
protocol and sample boundaries. Real speaker tail, Bluetooth latency and
first-syllable retention need device measurements during integration.

## Carry the request origin

A deliberate local microphone press or typed submission starts pressed. Every
GiveWords continuation is heard, including in Bypass. Missing marks default to
heard. The harness host gives a turn a token made for its origin, so a late call
is judged by the request it came from. Combine the mark with each later step or
helper using Origin::inherit, which keeps the stricter of the two. A new press starts a new request. It
cannot change a queued one. Changing modes ends the current window.

At dispatch the shell must classify the operation from trusted metadata and
apply Origin::requires_press in addition to the normal checks. A heard send,
delete, change or unknown effect needs one physical card press, even in Bypass.
Reads, showing and answers add no new card. An existing card should explain
why it is required. Never accept speech or a standing rule as that press.
The reducer does not enforce dispatch. Leave hands-free activation off until
the shell carries and checks the mark end to end.
