# Round 2: what changed, one line per critique point

Fable, 6 Dec 2026, for Y. "Taken" means it is in `concept.html`, `plan.md` or both. Frame ids are the
ones in the page's address (`#f=h2&solo=1`); every frame as rendered is in `frames-round2\`.

## The brief's seven fixes

| # | Fix | Result |
|---|---|---|
| 1 | The resident is Y; no "Pi" for the resident; `YPiBlock` becomes `YInk` | Taken everywhere. "Pi" now appears only in the list of helper programs. Kit: `YInk`, tokens `InkTokens`, lint rule `ink`. The shipped token `OneLineTokens.pi-gold` and the "Pi's words" comments in `one_true_line.slint` are retired in S6. The invented footer claim is gone. The day sky is called a proposal (S22) and is no longer drawn. |
| 2 | The 60-second scene | Rewritten, seven steps, 60 s (s1 to s7). Typed on camera with an Offline chip; the draft and a calendar event are made without a card; the one card is the send; "Take back" is pressed and works; it ends held, on s7. |
| 3 | Data before pixels | Order is S1, S2 (truth), S3 (receipts), S4 (a note's line becomes a promise), S5 (one person across apps), and only then S6 (ink), S7 (reveal), S16 (the hand). Round 1's S2 is split into S6, S20 and S21. |
| 4 | Draw nothing that cannot be built or is not true | No thread, no sheet, no "Email · Sent" page, no JSON, no line between windows. Each caption has "Built today" with a file and "To build" with a slice. |
| 5 | Gold means one thing; orange gets a shape | Gold is always an edge beside what Y wrote, changed or prepared. "Needs you" is always a diamond with a word. |
| 6 | The concept passes its own checks | The defects are fixed frame by frame below. I rendered all 31 captures and looked at each. |
| 7 | Feasibility of Hold Y in Slint | In `concept.html` ("How Hold Y is built") and `plan.md` ("Hold Y in Slint: the three questions"), with files and lines. |

## Critique §1: is the idea one of a kind

| Point | Result |
|---|---|
| Reads as a timeline widget on the wallpaper | Taken. The Waterline is off the desk. The signature is Hold Y. |
| The metaphor needs its caption | Taken. Dim, gold and a time need no metaphor. |
| What is different is drawn smallest | Taken. While held, Y's work is the only bright thing on screen, and the last line is 16 px semibold. |
| Depends on the photograph | Taken. No horizon. The desk darkens its own left side; see `d1` with `wall=warm` and `wall=plain`. |
| Depends on the data: a busy day stacks, an empty day is an empty line | Taken. At most three rows in a plain list, nothing to level. Frames `d0` and `h5` are the machine with no data. |
| Under windows it shrinks to marks that look like dead pixels | Taken. There is no day edge. With windows open the signature is the hold itself. |

## Critique §2: the scene

| Point | Result |
|---|---|
| "Knows" cannot be checked | Taken. The line is typed on camera (s1), offline, and the mark arrives under it (s2). |
| The act is the weakest, and asks permission | Taken. The draft and the event need no card (s3). The card is the send (s4). |
| "Allow for this session" means nothing here | Taken. It is not on the card. The code agrees: no session rule can cover `send_mail`. |
| The take-back is never used | Taken. s7. |
| The last frame looks like the first | Taken. It ends held, with a line taken back. |
| Too much reading | Partly. Words a viewer must read, by step: 9, 27, 23, 34, 12, 29, 14. The card as a whole is about 65 words. Not cut further: the whole mail and the address have to be on the card, since the code refuses to ask about a mail it cannot show whole. It gets 14 s. |
| Never shows local or cross-app | Taken. Offline through s3; three apps lit in s6; "Nothing else." |

## Critique §3: frame by frame

| Frame | Point | Result |
|---|---|---|
| d0, d1 | Three left edges | Taken. One text edge at x 96, one gutter for gold at x 70 (the shipped tick's place). |
| | Now marker like a cursor; two formats on the end labels; segments like a loading bar; labels on the snow ridge | Gone with the Waterline. A count is words. |
| | The bottom third says nothing | Not taken. The photograph is the rest; filling it is how the desk got busy. |
| d2 | The brief touches the dock; two primaries; five buttons; the people twice | Taken. The brief is three lines under the sentence, one primary, two buttons, the people once. |
| d3 | Tomorrow drawn at midnight | Taken. Tomorrow's rows sit under a "Tomorrow" label. |
| | `budget.ysheet` | Taken. "Budget 2027". |
| | Past events at full weight; a reminder counted as a receipt | Taken. The desk lists only what is next. A receipt is something written, changed or sent ("Not counted", in The hand). |
| s1 | A stem through a plate | Gone with the knots. |
| | Ember as an 8 px dot; Ember and gold on the lit peaks | Taken. A diamond with a word. Ember is only ever on the dock, the hand and the card; the desk's gold sits on the desk's own dark scrim, not on the lit peaks. |
| s2 | The desktop line leaks between windows | Taken. There is no such line, and no frame lets desk text show through a gap. |
| | A shell sheet wearing the Notes icon | Taken. There is no sheet. |
| | Four gold rules, one nested | Taken. One edge a block, never nested. |
| | Superscripts as the only affordance | Taken. The edge itself is pressed; the popover is drawn (`#f=a3&pop=cal`). |
| s3 | Header floats 80 px in; "Leaves this machine" wraps; the expiry reads as a divider; Decline is quiet | Taken. Flush left; a 150 px label column, one line; a 56 px segment beside the words; the refusal is an equal button. |
| s4 | The thread over Email; the collapsed card strip; the draft twice; a broken file name; Send in the title bar | Taken. All gone. File names do not break. |
| s5 | An invented Email page; a stale sheet | Taken. Email shows its Sent folder. |
| s6 | Same as d1 | Taken. See the scene. |
| a1 Calendar | Gold with a third meaning | Taken. The only gold in the month is the event Y added; in the day, the line Y prepared. |
| | Today is a faint border; "Tue" and "Tomorrow" twice; bad wraps | Taken. The shipped accent badge; once; no wraps. |
| a2 Memory | Two equal selection styles; states shaped like buttons; an empty pane; groups not in the data | Taken. The nav is a fill, the list a bar and a fill; states are words; the buttons follow the content; the groups are the three kinds the data has. |
| a3 Software | "64" four times; two primaries; an empty column; a pane 60 % empty; tidy but dull | Taken. Once; one; the column holds the row's action; the pane is gone. Agreed that it is an app pass, not the argument. |
| causes | JSON in the overlay | Taken. Words (`#f=s6&causes=1`). |
| system | Type on no shared grid | Taken. The date sits on the clock's baseline; line heights are multiples of 2 px. |
| | Gold and Ember 25° apart | Taken. Shape as well as hue. |
| | No large motion that is earned | Taken. The reveal: your hand causes it, and the lit things return in the order they happened. |

## Critique §4: facts and names

| # | Point | Result |
|---|---|---|
| 1 | "Pi" is not the resident | Taken. See fix 1. The audit's line 7 is corrected too. |
| 2 | Memory is the computer's | Taken. "What this computer knows about you. Kept on this machine." |
| 3 | A promise from a note line does not exist | Taken. It is S4, with S5 for the person; the captions say "to build". |
| 4 | The thread is drawn where the shell cannot draw | Taken. Gone. |
| 5 | The "Email · Sent" page is invented | Taken. Gone. |
| 6 | d0's caption said "tomorrow" | Taken. That frame is gone. |
| 7 | The dock is redrawn | Taken. It is a crop of the shipped dock from `p-desktop.png`; only the states are drawn over it. |
| 8 | S3 removed the ask field before Pranab's call | Taken. It is drawn as shipped; a switch shows the other option; it is call 2. |

## Critique §5: feasibility and the order

| Point | Result |
|---|---|
| Label levelling in Rust; horizon anchoring | Gone with the Waterline. |
| The thread | Gone. |
| Ink inside apps | Taken, and narrowed: ink marks blocks, not ranges inside text, because a child cannot undo its parent's opacity and a text field has one colour. |
| Risk 1, pixels before truth | Taken. S2 and S3 come first. |
| Risk 2, S2 is six slices | Taken. S6 (ink), S20 (one ground, alone, with Alt+Tab pictures), S21 (reference, CI, the `motion` rule alone). |
| The `gold` lint hard-codes file names | Partly. The rule `ink` still needs a list of who may name the colour; it is the rule's own data, by component, not scattered. |
| Risk 3, the name before S2 | Taken. Settled by the brief. |
| Risk 4, the demo is last and largest | Partly. S19 is still late. Hold Y (S3, S6, S7, S16) works over what the helpers already do and can be filmed before the scene exists. |
| Risk 5, `ui-preview` is not in CI | Taken. S21. |

## The critic's Hold Y: where I changed it

| His | Mine, and why |
|---|---|
| The last line is at the top of the column | It is at the foot, nearest the Y. Your eye is where your hand is, and it never scrolls. |
| Hold, with a Take back on each line | A held pointer cannot press anything. Hold is for looking; slide up and let go and the hand stays open; Esc or the Y again lets go. |
| A corner tag on a foreign window | The shell cannot draw on another program's window (it is one fullscreen window behind them). The hand names it in a line instead (`h4`). |
| Each window dims "its non-ink content" | Per block, not per range (see §5). An app that has not opted in dims whole and still says its count. |
| A time tag on each lit thing | The block's own time becomes the tag. Nothing is laid over the text and nothing moves. |
| Hold Super+Y | Super+Y is taken: it asks Y about the window in front (`config/labwc/rc.xml` l.328). v1 is the pointer; the key is call 3. |
| "Check whether the theme channel can carry one more flag" | It exists and is a 2 to 10 s file poll (`watch.rs`). The reveal uses the control socket and ends in the same per-window global. |
| A 320 px column | 380 px, so no line wraps beside its button. |
| Three "next" rows with a gold line under each that has something prepared | Taken, and the rows never repeat the thing the sentence is about. |

## Found on the way (also in `audit.md`)

- The shipped code calls the resident "Pi" in `one_true_line.slint` and `one_line_tokens.slint`. That is
  where round 1's name came from. S6 fixes it.
- A card brings the whole shell in front of the windows (`card_front.rs`). The concept now draws that
  truthfully (s4): the windows step back and return.
- The scene's "make without asking" touches the 18 Nov decision (#1313). By the code it is consistent;
  it is still his call (call 1 in `plan.md`).
