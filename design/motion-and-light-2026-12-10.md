# Motion and light

10 Dec 2026. Direction for the look and feel of Yantrik OS, after Pranab's "make the UX jaw dropping and spectacular with effects, and very very efficient". Design calls here are Fable's.

## The idea: everything comes from somewhere

Nothing on this desktop appears from nowhere or vanishes into nothing. Every surface has an origin and a destination, and both are real:

- A window grows out of the dock icon that opened it, and goes back into it when it is minimised or closed.
- Y's work arrives from the gold Y: a thread of gold runs from the Y to the thing Y is making, and stops when the work stops.
- The lock screen lifts off the desk and shows it exactly as it was left.
- A Space is a place. Changing Space is travel in one direction, and the same direction back.
- The photograph is the light. The sky follows the hour, and glass shows the photograph behind it.

This is what makes the motion spectacular and also what keeps it honest: each effect teaches where a thing lives. An effect that explains nothing is not built.

## What exists today (measured 10 Dec)

- **Every installed machine draws on the CPU, including one with a graphics chip.** The installer writes `WLR_RENDERER=pixman` and `LIBGL_ALWAYS_SOFTWARE=1` into `/etc/yantrik/session.env` for all machines (`crates/yantrik-ui/src/wire/installer.rs`, `SESSION_ENV_DEFAULTS`). The compositor and every app then use software rendering. `render_backend.rs` records one full-screen repaint of the desktop at about 96 ms on that path.
- VM 541 has a `virtio` display with a render node and no 3D. Its host has a Matrox G200 and no GPU, so test VMs stay on the CPU. A render node alone is therefore not evidence of a GPU.
- The compositor is our own labwc build (`packaging/labwc`, two patches). It has no window animation at all: windows cut in and out.
- The shell is one fullscreen Slint window. Slint's software renderer draws no `drop-shadow` and no blur.

So there are two tiers, and every effect is designed for both:

| Tier | Machines | What it can do |
|---|---|---|
| **GPU** | Real hardware with a graphics chip | Scale, blur, shadows, 60 frames a second |
| **CPU** | VMs, machines with no usable GPU | Move and fade existing pictures; small scale changes; pre-made blur |

## The efficiency rules

1. **GPU when there is one.** The session chooses its renderers at start from the kernel driver behind the render node. `i915`, `xe`, `amdgpu`, `radeon` and `nouveau` mean a GPU. `virtio_gpu` without 3D, `llvmpipe` or nothing mean CPU. An explicit setting always wins.
2. **Draw once, move in the compositor.** A transition animates pictures that already exist. No app repaints because a window is opening, closing or moving.
3. **A budget, and a governor.** A transition frame may cost 8 ms on the GPU tier and 16 ms on the CPU tier. The compositor times its own transition frames. When a machine misses the budget it steps down: full motion, then move and fade with no scaling, then fade only, then cut. The step is remembered per machine.
4. **Nothing at rest.** When nothing is happening, nothing animates. Idle CPU stays under 1 % of a core.
5. **Short and interruptible.** 120 to 320 ms. Springs, not linear ramps. A new action takes over a running transition from where it is.
6. **Reduce motion is honoured everywhere,** in the compositor as well as the kit: transitions become short fades or cuts.
7. **Every effect ships with numbers:** frames drawn, worst frame, and CPU time, on VM 541 (CPU tier) and on one GPU machine.

## The moments, in build order

1. **G1. GPU when there is one.** Rule 1. It makes every screen smoother on real hardware before any effect exists.
2. **M1. Windows come from the dock.** A labwc patch: open, close, minimise, restore and maximise animate in the compositor. The dock tells the compositor where each app's icon is (`zwlr_foreign_toplevel_handle_v1.set_rectangle`, the standard request for this). The governor of rule 3 lives here.
3. **K1. The kit moves.** Spring tokens and a `Motion` tier in the design tokens. Buttons press, toggles spring, lists reorder, menus and popovers grow from what was clicked. Each repaints only its own region.
4. **L1. Glass.** The bar, the dock, panels and the launcher sit on a blurred copy of the photograph, made once per wallpaper as a picture (CPU-safe). The GPU tier gets live blur later.
5. **S1. The living sky.** The one photograph graded for dawn, day, evening, dusk and night, changed by the real clock (prototype of 13 Nov).
6. **U1. The lock lifts.** Unlock raises the lock screen off the desk.
7. **O1. The overview.** One key spreads every window out with the Spaces along the top; type to filter. It reuses the Alt+Tab renderer's live window pictures.
8. **Y1. The gold thread.** While Y acts in a window, a thread runs from the Y to that window. Hold Y's reveal becomes one sweep of light across the screen instead of separate fades.
9. **W1. Snap, Spaces, desk sections,** from the "Yantrik Windows, Alive" concept, on top of M1.

## The architecture this needs (decided 10 Dec, after "I want the best possible in industry")

Effects on top of today's structure would be decoration on a slow base. Four changes to the base come with the moments above.

1. **Rendering is GPU-first, chosen by measurement (R1).** G1 turns the GPU on. R1 then measures Slint's three renderers (Skia, FemtoVG, software) on both tiers: frame time, idle cost, memory, and how sharp 12 to 14 px text is. Skia is the candidate for both tiers, because it draws shadows and hinted text on the CPU as well. The numbers decide.
2. **The shell stops being one fullscreen window (C1).** The bar, the dock, the launcher, Y's panel, toasts and the wallpaper each become their own layer-shell surface, on one shared crate grown from `yantrik-y`'s Slint-on-layer-shell platform. The 13 screens still inside the shell become real windows (#253). Then the compositor can slide and fade each surface (rule 2), a toast is never behind a window (#1223), and opening Settings no longer covers every app (#733).
3. **The lock is the compositor's, not a screen (C1).** The lock moves to `ext-session-lock-v1`, where the compositor guarantees nothing else is shown or receives input, including when the lock's own process dies.
4. **The compositor stays our labwc for now.** M1, the overview and Spaces go in as patches. Blur, shadows and round corners on the GPU tier are tried with scenefx (a replacement for the wlroots scene renderer) as a spike. The decision to write our own compositor on Smithay is taken after O1, on one question: can patches still carry what the design asks?

**A scoreboard keeps it efficient (P1).** Each nightly records, on VM 541: boot to desktop, app launch to first frame, worst frame of each transition, idle CPU and memory. Each has a budget, and a regression past it fails the run.

## Scenes: more than one desktop (Pranab, 10 Dec: "let's make these as modes, like we used to have themes")

Pranab does not like the Lake desktop's layout and asked for a science-fiction one. The concept shown was "Yantrik Bridge". His decision: the desktop becomes a choice, like a theme. He calls these modes. This document calls them **scenes**, because "mode" already names how far Y may act (Ask first, Auto) and dark or light.

A scene is a theme that also brings a layout. It grows out of today's `Theme` (`crates/yantrik-ui/src/wire/theme.rs`: a palette and a wallpaper, applied live to the shell and to labwc).

**One desk, many scenes.** The facts on the desk are the same in every scene and come from one place: the time and the day's events, the one true line, Y's state, today's receipts with take back, promises, what left this machine, and the machine's own readings. A scene decides only how they are drawn.

**What a scene brings:**
- the desk's layout and its background;
- a palette, type and corner style, through the design tokens, so the apps follow it without changing their own layout;
- the window frame's style, and the style of the motion (a scan line in Bridge, a plain grow in Lake).

**What no scene may change:**
- the facts above are all present, or one key away;
- gold is Y, ember is needs-you, and nothing else uses them;
- the dock's behaviour, the keys, Hold Y, cards and take back work the same;
- text contrast, reduce motion and the efficiency rules hold.

**A scene is data, never code:** tokens, pictures and a layout chosen from the layouts the shell ships. That keeps a scene made by someone else safe to install later.

**Which scenes.** Three at most until one is excellent, because every scene is checked on every screen:
1. **Bridge**, the new default: the horizon is the day, Y is the ship's mind.
2. **Lake**, today's desktop, kept as the quiet one.
3. **Console**, text first and the lightest to draw, for people who live in a terminal.

**Order.** The scene switch and Bridge's desk are built in today's shell first (the desk is one component, `desktop.slint`), so it can be seen on a test VM soon. The panels become their own surfaces with C1.

## What stays out

- Motion that runs when nothing is happening: breathing, drifting, particles.
- The system accent following the scene: teal means a mind and amber means needs-you, and those stay reserved.
- Bounce or magnification of the dock at rest. A launching app's icon may pulse until its window appears, because that is real state.

## Proof

A recording made inside the machine (not through the VM console, which drops frames), with rule 7's numbers, on the PR of each slice.
