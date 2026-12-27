# Talk and it happens: the architecture

Agreed by Y and Codex on 27 December 2026 (#1765), after the owner's word of 26 December: do what Skydive does and more, at a
fraction of the cost. Skydive sends the screen as video and the voice to a cloud model and takes the mouse. We do not need
pixels: our windows say what they show and what they can do.

## The rules that stand

1. **Nothing changes before the sentence is finished.** Partial words may prepare a target or light it up. "Thursday, no, Friday"
   is one intent. Stop and Cancel work before anything is allowed to begin early.
2. **A place is never guessed.** A control is pointed at only when its own window says where it is, now, and it is the only one that
   fits. Otherwise the answer is words. Coordinates from a model are never used.
3. **Pointing changes nothing** and needs no permission. Doing it is a second, ordinary request, with today's modes, cards and lock.
4. **One request, one id, one Take back.** What a request did is undone together.
5. **Sound stays on the machine** (#1786). A mind gets text. Allow can never be spoken.
6. **No AI where none is needed.** The instant lane answers first; the Mind gets what is left.

## The way of a sentence

```mermaid
flowchart LR
  K[Typed, or spoken with the key held] --> W[Words, with an id]
  W --> L{Instant lane<br/>yantrik-say}
  L -->|a command it knows| A[Act] --> R[Receipt, one Take back]
  L -->|where do I ...| P{Places}
  L -->|everything else| M[The Mind] --> A
  M -->|where do I ...| P
  P -->|one control, seen now| G[Ring and one sentence]
  P -->|none, or two| T[Words only]
  G -->|do it| L
```

Partial words go the same way with a mark that they are partial: the lane may answer with a target to light up, never with an act.

## Places

A window publishes, beside its actions, the controls a person can be led to:

| field | what it is |
|---|---|
| `id` | the stable id of the action or setting it belongs to (`shell.set_wallpaper`) |
| `words` | what people call it, from the app, not from a model |
| `rect` | the visible part of the inner hit area, in logical pixels of the window |
| `window`, `revision` | whose it is, and of which state |

- **Our windows (Slint)** publish them. Settings comes first: its search ("Find a setting") already knows which words lead where.
- **Other programs** come through `a11y-service`: the extents of one visible, showing control that alone fits the words. Where a foreign
  window stands on the screen is known only from a gesture of the person (the locator of Y Anywhere) or from a compositor feature
  with a review of its own. Until then: words.
- A place goes out of date with its revision, and with movement, a window in front, the lock, Private mode or a card. The ring goes
  at once.

## The ring

- **Step one, in our own windows:** drawn by the window itself, over the control, from its own geometry. No screen coordinates at all.
- **Step two, over others:** the line surface of Y Anywhere (`yantrik-y`, `panel.rs`): overlay layer, empty input region, no keys, no
  reserved space.
- First light's palette, small; with reduced motion a still ring. The installer's renderer and the Resident stay out of it.

## Speech

Push-to-talk first; the wake word (#1807) stays an option of #1786 until its misses and false wakes are measured in a real room.
For words while they are spoken: Vosk on the CPU (Apache 2.0, as are its small English, German and Hindi models), measured against
today's Whisper on the same recordings: first stable intent, how often it changes its mind, CPU, false starts. Whisper keeps the
final text during the trial.

## How we measure

Thirty things people say, typed and spoken, filmed, judged by the desktop's state (`tests/arena`). For each, from the start and
from the end of the words: first **right** feedback and verified completion, p50 and p95; wrong acts; corrections. Among them "open
notes" after an answer that ends in an offer (#2042).

Goals: first right feedback under 0.5 s where no AI is needed and under 2 s otherwise; a simple act done in under 1 s without AI and
under 5 s with a model at home; no wrong act that cannot be taken back in one press.

## The order

| | what | done when |
|---|---|---|
| 1 | The measure, and **"Where do I change the wallpaper?"**, then **"Do it"**, in Settings | the ring stands on the real control within 0.5 s, typed and spoken, and never on a wrong one |
| 2 | Stop and Cancel for everything that runs, one id and one Take back for a request | "stop" ends it within 0.3 s, also while it speaks |
| 3 | Every setting and every app of ours answers "where" | a test holds that no published action is without a place or a reason |
| 4 | Words while they are spoken prepare and light up | the target is lit before the sentence ends, and no act begins early |
| 5 | It says what it does, in one short sentence, from a voice on the machine | |
| 6 | Other programs: place and hands through the accessibility tree, two or three requests side by side | |

Not in here: gestures (#1781), a picture of the screen for a model (#1465), and any change of what asks and what does not.
