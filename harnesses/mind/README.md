# Yantrik Mind

The first-party mind. It is not a harness of ours to install: the image carries it beside the OS
in `/opt/yantrik-mind`, and the first boot sets it up under its own account
(`yantrik-minds-firstboot.service` runs `yantrik-update migrate-minds`, #713 / PR #749), which
installs and starts `yantrik-mind.service` and its memory service.

Its memory is its own YantrikDB, `/var/lib/yantrik-mind/mind.db`, under the Mind's account: the
person cannot read that directory, and the Mind's unit cannot reach `/opt/yantrik/data`. Every
other mind gets YantrikDB too, a file of its own (#677).

Its model is never set by an install. "Use Yantrik models" on its row, with its card, is the one
way it is offered the gateway (yantrik-mind E.PROV2: loopback only, kept as a provider of its
own, never as its local private lane); until then it keeps the provider the person chose for it.

**Settings → Minds** lists it with *Install*, which runs `harnesses/lib/install/mind.sh`:
it checks the service is running and that the Mind has attached to the desktop, and records it
as installed only then. When the first boot did not set it up, the row says to run, once:

```sh
sudo yantrik-update migrate-minds
```

Once attached, it is offered for *Use* like any other mind (`yos act shell use_harness id=mind`).

## The front (`YANTRIK_MIND_FRONT=plain`, #1910)

By default the engine answers the desktop, as it always has. With `YANTRIK_MIND_FRONT=plain` in
the Mind's own settings (or a drop-in of the unit), `yantrik-mind-launch` starts two processes in
the one unit, as `yantrik-mind`: the engine with `YM_HARNESS=off`, and the **front**
(`yantrik_mind.py`), the plain tool loop DeepSeek runs too (`harnesses/lib/plain_loop.py`), which
alone attaches as `mind`. Either one ending ends the other and the unit restarts. Going back is
removing the line.

- **Voice**: `voice.txt`, only what this version does (design ARCH9, section 7), then the shared
  everyday and files lines, then how to use memory. The prompt is the same bytes every turn; the
  machine's state now goes with the message.
- **Model**: the one picked for `mind` in the desktop, through the gateway, by the hand-over the
  engine takes (`POST /provider`, which writes `YM_GATEWAY_URL`, `YM_GATEWAY_KEY` and
  `YM_PRIMARY_BRAIN=yantrik-gateway:picked` in the Mind's settings). The front reads those lines
  each turn and nothing else, and only from a loopback gateway.
- **Memory**: the engine's, at `127.0.0.1:7440/mcp`, as `memory_remember`, `memory_recall`,
  `memory_beliefs`, `memory_explain`, `memory_forget`, with the per-turn `mem-` credential the
  desktop issues with the turn. Never the machine token. With no credential, or no answer in 2 s,
  the turn goes on without them. A read marks the conversation private-read (`taint_mark`, as the
  bridge does) before the model sees it; if the mark cannot be made, the result is withheld.
- **Account**: the front refuses to start from any account but `yantrik-mind`.
- **The engine's own loops**: in `plain`, the launcher turns off the ones that call a model or
  speak unprompted (`YM_PROACTIVE`, `YM_KNOCK`, `YM_PATTERNS`, `YM_DMN`, `YM_HOME_WATCH`,
  `YM_HA_EVENTS`) unless the person's own line says otherwise.
