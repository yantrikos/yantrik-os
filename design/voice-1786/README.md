# Just say “Yantrik”

Open [index.html](index.html) locally in a browser. The page is self-contained. Y can publish that single file for review. The First light landscape and icons come from [the desktop concept](../ui-revamp-2026-12-16/index.html).

This is a silent, scripted walkthrough. Buttons stand in for speech. The ribbon, microphone light, text delivery, privacy receipt and app windows are simulations. There is no microphone access, model, network request, persistent storage or system action.

## A short walkthrough

1. Choose **Enable wake word**. The quiet blue indicator means only the detector is armed. Choose a mind and click **“Yantrik, open my notes.”** Watch the light turn green, the words arrive, then the narration and the reply as Notes opens.
2. During the reply, choose **Interrupt and speak** and ask **“What’s next today?”** Or wait for the 15-second follow-up window. Let it expire to return to the prior mode.
3. Try **“Yantrik”** on its own. Press Escape to end the turn. Choose **Disarm** to keep push-to-talk only. The preview accepts Space when a control does not have focus. The desktop shortcut is Super + Shift + Space.
4. During a request, try Private mode, Lock, or **Microphone off** in settings. Each stops the turn and clears the wake setting. Leaving the mode never re-arms it. Use **Simulate** to try a missing microphone or speech model.
5. Choose **What left this machine** to inspect the simulated last delivery. Reload the page to reset the entire session.

## What still needs native verification

All timings are illustrative. The proposed detector would continuously overwrite 1–2 seconds in memory, without saving, transmitting or transcribing pre-wake audio. The selected mind would receive only the person's transcript. Native dispatch, permissions, audio handling, model provenance, packaging, wake accuracy, CPU cost and latency need separate implementation and testing under [#1786](https://github.com/yantrikos/yantrik-os/issues/1786).

![First-run choice](welcome.jpg)

![Voice Lens with Notes](reply.jpg)
