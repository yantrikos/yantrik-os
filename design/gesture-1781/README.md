# Hands in the air

Open [index.html](index.html) locally. This standalone First light concept for [#1781](https://github.com/yantrikos/yantrik-os/issues/1781) needs no server, camera, microphone or model. The desktop, apps, paths and approval card are simulations. The landscape and icons come from [the First light desktop](../ui-revamp-2026-12-16/index.html).

Choose **Try with mouse**. Pick a gesture to watch it, or use the right arrow beside **Replay** to set up the next one for practice. On narrow screens, scroll the gesture list sideways. **Stop** resets the example. The demo respects reduced motion.

| Gesture | Try it yourself |
| --- | --- |
| Point | Move the glow into the ring. |
| Pinch | Click the Garden review note. |
| Pinch and drag | Move the window by its title bar. |
| Open palm | Hold the empty sky. Follow the gold lines from Y to the note and draft, then release. |
| Swipe sideways | Drag across the sky in either direction to switch apps. |
| Swipe down | Drag down to clear the desk. |
| Spread two hands | Hold Shift and drag sideways, or spread two fingers apart. Select a window from the overview. |
| Point and speak | Click the note for “that” and the outline for “there”. Both clicks stand in for speech and pointing. |

## Privacy and approvals

Hand control starts off. The green light is labelled **Simulated**. Select it to inspect **What left this machine**. Turning hand control off, hiding the page or leaving it stops playback. No images or landmarks are captured or stored.

Choose **Test an approval** and try the air pinch. The gesture dispatcher rejects input while a dialog is open. It can only invoke named desktop actions and never generates clicks or keystrokes. The practice card checks for a matching primary mouse press and release on the same button. It only displays a message. Browser events cannot establish physical hardware provenance.

For the native shell, keep the gesture channel separate from trusted device input. Assign origin at the input boundary, never from a field supplied by the sender. Carry that origin through hit testing and dispatch. Reject gestures, injected input and unknown origins before arming an approval or changing hand control. Recheck the physical source, pointer, button and card on release before granting anything. A gesture must never enter the trusted path through an emulated mouse.

Only a person could opt into native capture. The camera light would follow the open device, with immediate teardown on disable. Process and discard frames locally. Send only named actions and positions to the shell. No frames or landmarks go to agents. Native work and hardware testing are outside this concept and require separate approval.
