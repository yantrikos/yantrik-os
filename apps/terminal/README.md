# Yantrik Terminal

Persistent PTY shells in tabs, on YantrikApp. The crate's own guide is the doc comment at the top of
`src/lib.rs`. This file holds the rules that cross files.

## Suggestions: rules the drawing (#1661, slice 2) must keep

The engine (slice 1) learns the prompt from the shell's marks (`shell_marks.rs`, `learn.rs`), keeps
what worked (`history.rs`) and fills `Tab::suggestion` (`suggest/`). Nothing draws it yet. When it
is drawn and its keys are added:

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
- **No listing on the UI thread, and none on a network mount.** Accepting or updating a list must not
  trigger a path listing of a network or FUSE file system, and the list updates without blocking
  typing: path rows come from a thread with a deadline (`suggest/files.rs`) and late rows are
  dropped.

The marks are believed only when they carry the shell's nonce (`shell_marks.rs`): the nonce is never
drawn, logged, described or written to disk, and `Marks` must never be given a way to print it.
