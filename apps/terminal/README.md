# Yantrik Terminal

Persistent PTY shells in tabs, on YantrikApp. The crate's own guide is the doc comment at the top of
`src/lib.rs`. This file holds the rules that cross files.

## Suggestions: rules the drawing (#1661) keeps

The engine (slice 1) learns the prompt from the shell's marks (`shell_marks.rs`, `learn.rs`), keeps
what worked (`history.rs`) and fills `Tab::suggestion` (`suggest/`). Slice 2 draws the grey continuation
(`ghost.rs`, the pane grid's `ghost` fields) and adds its keys (→ End Ctrl+→ Esc, "Suggestions" in More); the
list under the line is not drawn yet. These hold for both:

- **Only at the shell's own prompt.** Never draw, and never accept with → or Tab, a suggestion while
  the phase is not `Typing` at the shell's prompt. Show none on the alternate screen (vim, less), at
  an echo-off prompt, or while a command runs (`Phase::Running`).
- **Enter sends exactly the typed bytes.** Accepting a suggestion types it into the pty as the
  person's own text, visible on the line, and is never sent with a `\r`: the person still presses
  Enter, and what runs is what is on the line. A row whose `line` has a control character (`\x1b`,
  `\r`, `\n`, `\x03`) is dropped or shown escaped, never written to the pty raw.
- **Draw suggestion text as text.** Strip escape sequences and bidirectional or zero-width
  characters before drawing, so a kept entry cannot repaint the screen or hide what will run.
- **Nothing reaches a Mind.** The suggestion, the typed text and the history are not in `describe`,
  the notice line, a log line or any action's answer, and nothing is drawn in a Mind's copy or in a
  Mind's own tab (`learn` does not fill them there; keep it so).
- **Path rows are never waited for.** Not on the UI thread, not with a deadline: the listing starts
  on a worker (`suggest/listing.rs`) and its rows arrive later as `Command::PathRows`; draw them when
  they come, and only if the typed text is still the text they were made for. Never turn the first
  version's short wait into a permanent one.
- **Accepting a row starts no listing and no `stat`.** Inserting `cd ~/nas/` must not look inside
  `~/nas`; the next listing happens when the person types again, under the same rules (a folder is
  listed only after the mount table says it is local, `suggest/mounts.rs`; a link is shown as a link
  and never followed).
- **Grey text only when the line is certain.** Use the line only while the phase is `Typing` and
  `typed()` is `Some`. Reverse search (Ctrl-R), vi mode and a line readline has redrawn make `typed()`
  `None`: show nothing then, and do not guess.
- **Every row's text is untrusted for display.** Do not show a `ghost` for a history row that holds a
  `\` line continuation, a `;` after a secret-looking word, or a control character, even if it was
  kept; strip what must not be drawn (above) from every row.
- **History writes never block the UI thread.** `History::record` queues and returns; keep it so.

The marks are believed only when they carry the shell's nonce (`shell_marks.rs`). The nonce is **never in
an environment variable and never in the text of `PS1` or `PS0`** (the shell gets it on fd 3 and the
prompt holds only the names of unexported variables), and it is never drawn, logged, described or
written to disk. `Marks` must never be given a way to print it.
