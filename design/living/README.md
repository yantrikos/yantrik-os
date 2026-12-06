# The living design: Hold Y

The one source of truth for how Yantrik OS looks and moves. Every UI slice is built from it and checked against it. It changes when we learn something, and the change lands here first.

**The idea.** Hold the gold Y and every Yantrik window dims, except what Y wrote, changed or prepared today. That work stays lit in place with its time. A list above the Y gives each act its Take back, and ends with what left this machine today.

A guest assistant cannot show you this. A resident can, because the OS stands where every action takes effect.

| File | What it is |
|---|---|
| [concept.html](concept.html) | The clickable concept: the desktop at rest, Hold Y, the 60-second scene, three apps in the system, and the system itself (tokens, type, the motion cause table, the components). Open it in a browser; `#f=<frame>&solo=1` shows one frame at 1280 × 800. |
| [plan.md](plan.md) | The build order: slices S1 to S22, each with its files, its check on the test machine, and what is built versus to build. |
| [audit.md](audit.md) | Every screen of the 6 Dec nightly, ranked worst first. |
| [critique.md](critique.md) | The independent critique of round 1, which replaced the round 1 signature (the Waterline) with Hold Y. |
| [changes.md](changes.md) | Round 2's answer to each point of the critique. |

## The seven checks

A screen ships when all seven hold on the test machine at 1280 × 800:

1. **Nothing overlaps or is cut.** No control over a header, no "…" in a title bar, no row sliced by the band the dock sits in.
2. **One primary, one empty state, one title.** The same fact is said once.
3. **Columns are columns.** Tabular data uses `YTable`.
4. **One ink.** Everything of Y's has its gold edge, opens to its source and names its take-back. Nothing else is gold.
5. **No internals.** No paths, ids, tool names, floats or config keys in a sentence a person reads.
6. **Every motion is a row in the cause table.** If nothing real caused it, it does not move.
7. **The name opens it.** Typing the screen's name in the launcher opens that screen.

## Rules for every slice

- **Data before pixels.** No slice draws something whose data another slice has not landed yet.
- **Honesty.** Nothing is presented as built until it is. The plan marks each piece built or to build.
