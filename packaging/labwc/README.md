# Yantrik's labwc

Debian's labwc 0.8.3-1 carries eight patches.

- **window switcher renderer**, so Alt+Tab can be drawn by `yantrik-switcher` while labwc keeps the keys (design: `design/alt-tab-deep-2026-10-18.md`, #867; compositor work: #849);
- **window locator**, so the Y can tell which window the person pointed at and see it (design: `design/y-anywhere-2026-11-22.md`);
- **window motion**, so windows open from and close into their dock icon, minimise, restore and change box in the compositor (design: `design/motion-and-light-2026-12-10.md`, #1597).
- **desktop protection** keeps the startup desktop visible when a client requests minimization (#1790).
- **window placement** staggers floating apps and keeps ordinary focus changes still (#1795).
- **push-to-talk** sends Super+Shift+Space from a physical keyboard to the trusted startup client (#1786), and since revision 19 tells it when the key goes down and when it comes up (#1952).
- **Mind View frames** keep the nested display readable behind another window or while minimized (#1816).
- **Chat placement** keeps a launched app beside the conversation and leaves typing in the chat (#2059).

| File | What it is |
|---|---|
| `debian-patches/yantrik-chat.patch` | Placement, keyboard focus and restoration on chat close. |
| `test/title-bar.sh` | A window that came up with its animation has a whole title bar: corners, title and buttons, looked at in a picture. |
| `test/chat.sh`, `test/chat-probe.c` | Headless launch, click, restoration and dock checks. |
| `labwc-window-switcher-renderer-unstable-v1.xml` | The switcher protocol. The one copy: `crates/yantrik-switcher` generates its bindings from it. |
| `yantrik-window-locator-unstable-v1.xml` | The locator protocol. The patch carries the same bytes. |
| `yantrik-launch-origin-unstable-v1.xml` | The launch origin protocol (#1724). The chat patch completes version 7 of this file. |
| `debian-patches/series` | The order the patches apply in. `build-deb.sh` fails if a `.patch` here is not listed exactly once. |
| `debian-patches/yantrik-window-switcher-renderer.patch` | The switcher change, and the launch and capture code both patches use (18 files, ~1,400 lines). |
| `debian-patches/yantrik-window-locator.patch` | The locator change, on top of the first (16 files, ~1,600 lines). |
| `build-deb.sh` | Builds `labwc_0.8.3-1yantrik26_amd64.deb` (`REVISION` in the script, now 26, raise it when a patch changes) in a Debian 13 system with deb-src. CI runs it for every published build (`iso.yml`), and the bundle ships the .deb. |
| `test/switcher-probe.c` | A renderer that only logs. Used to test the switcher protocol without the real UI. |
| `test/voice-probe.c`, `test/voice-keys.c`, `test/voice-key.sh` | A startup client that logs the voice events, and a script that drives a nested labwc with a physical-looking keyboard and checks them (#1952). |
| `test/locator-probe.c` | A locator that only logs, driven from a command file. Used to test the locator protocol without the real UI. |

## What the motion patch does (#1597, M1)

`debian-patches/yantrik-motion.patch`, on top of the other two (`src/motion.c`, `src/motion-core.c`, `include/motion*.h`, tests in `t/motion.c`).

- **How.** A transition never repaints a client. labwc takes one picture of the window (its scene subtree with borders and titlebar, rendered at its own size into an ARGB8888 buffer labwc owns; if the renderer cannot give one the transition is a cut) and moves that picture as a `wlr_scene_buffer` above the windows: place, size and opacity set on each output frame (`output_frame_notify` calls `motion_frame_begin/end`). The real window is in its final state from the first frame and takes the input; the picture has `point_accepts_input` returning false. While the picture stands in for it the real window's buffers are made see-through and its decorations hidden (again on every frame, so a subsurface or decoration made meanwhile is hidden too), then restored at the end. A close works after the client's surface is gone, because the picture is labwc's own copy.
- **A real window is never left see-through.** Every way a transition can end without its last frame finishes it as a cut and makes the real window visible at once: the output being destroyed or unusable, the two early returns of `output_frame_notify` (session not active, no scene output), the session going inactive (a listener on `wlr_session.events.active`), the view being destroyed (a close outlives it, an open does not), the view moving to another output, an unmap while a transition runs, the tier going to `off`, the compositor reconfiguring (`reload_config_and_theme`), and shutdown. All call `motion_cut_output` / `motion_cut_all` / `view_cut` in `motion.c`.
- **What moves.** Open (view_impl_map: first map; the picture is taken at the next output frame, once the first buffer is in), close (before the scene node is disabled in `xdg_toplevel_view_unmap`/`xwayland_view_unmap`), minimise and restore (`_minimize` sets `view->motion.restoring`), and box changes: maximise, restore size, snap to an edge or region, and the fullscreen toggle (`motion_view_box_begin` is called from `view_maximize`, `view_snap_to_edge`, `view_snap_to_region` and `view_set_fullscreen`; the next `view_moved` starts the picture from the old box to the new). A drag-resize is not one of them: it follows the pointer and stays a cut. Timings are in `include/motion-core.h`; First light changed them (below). A new transition on a window takes over from the picture's current box and opacity.
- **The curve is a choice.** One ease-out `cubic-bezier(0.2, 0, 0, 1)` for every transition, not a spring. The design's "springs, not linear ramps" is read as "no linear ramps": a spring would need a state per transition and the curve already gives the fast start and soft landing. Changing it is one constant block.
- **Icon rectangles.** `zwlr_foreign_toplevel_handle_v1.set_rectangle` (ignored before) is stored per view and per app id: a ring of the last 64 apps (the oldest is overwritten; an empty rectangle removes the app's entry), so a window opening in an app that has an earlier rectangle gets the button's place. `set_rectangle` has no `since` in `wlr-foreign-toplevel-management-unstable-v1.xml` (read in the wlr-protocols repository), so it exists from version 1 of the handle. The surface the request names is the dock's client's, on a connection that is not the shell window's, so a surface that is not one of our windows is read as relative to the origin of the output the window is on (where the fullscreen shell window sits). No rectangle known: the window grows from 92 % of its own size at its own centre.
- **Tiers.** `full` scale, move, fade; `plain` move and fade, the picture keeps its size; `fade` opacity only; `off` cuts. `<yantrikMotion tier="auto|full|plain|fade|off" reduced="yes|no" />` in rc.xml. Auto starts `full` with a GPU renderer and `plain` with pixman.
- **The governor** compares added motion work to an 8 ms GPU or 16 ms pixman budget. Each frame counts the motion work before commit and the time over a running mean of commits without motion. Until the first quiet frame, only the motion work counts. Minimise and close capture before the frame callback, so the governor also takes the maximum of the measured frame cost and that separate capture. Only uninterrupted, completed transitions after the first 20 s count. Three consecutive over-budget transitions lower the tier one step. A fixed rc.xml tier disables the governor.
- **Saved steps** in `$XDG_STATE_HOME/yantrik/motion-tier` have the form `<tier> <build key>`. At startup and reconfigure, labwc reads `VERSION_ID` and the inode and change time of `/opt/yantrik/bin/yantrik-ui`. This catches test installs that preserve the OS version. Replacing the file or changing its metadata can cause a fresh measurement. Without an installed shell the key remains the OS version alone. A mismatched saved step is discarded on startup. A build change or change to the person's motion setting on reconfigure clears the learned step. The separate reduce-motion and motion-request files stay in force.
- **Pixman minimise** starts the 260 ms clock on its first output frame. Focus transfers immediately. While the window moves to the dock, the newly revealed window on that output needs no second focus picture. Explicit launch origins and other outputs keep their transitions. Run `bash packaging/labwc/test/motion-minimize.sh` as a regular user with labwc, foot, wtype and wlrctl installed. The probe uses a temporary headless output and repeats the two-window case three times after startup. Pass `--baseline` to collect timings on revision 13.
- **Reduce motion** is `fade`. It reaches labwc by `reduced="yes"` in rc.xml, or, because rc.xml is root's, by the shell writing `yes` to `$XDG_STATE_HOME/yantrik/motion-reduced` and running `labwc --reconfigure` (the way theme changes reach it, wire/theme.rs). The file is looked at when a transition starts, at most once a second. The shell has no reduce-motion setting that writes it yet (nothing sets `MotionPrefs.reduced` today; K1), so the writer is not built.
- **Where the lines go.** labwc's output (stdout and stderr) is appended by `yantrik-session` to `/opt/yantrik/logs/yantrik-os.log` (the previous run is `.1`), not to the journal, and labwc logs errors only unless asked. To see motion: as root write `debug` to `/etc/yantrik/labwc-log` (or `verbose` for just the start tier and any step-down), restart the session, then `grep motion: /opt/yantrik/logs/yantrik-os.log`. Delete the file and restart to turn it off. Without the file the lines are not written at all. The word is lower case, alone on the first line. **`debug` also logs the app id and the title of every window that opens, private windows included** (a page's title, a document's name, a mail's subject), to a file kept for one more session as `.1`: use it on a test machine, then delete the switch and both log files. `verbose` logs no titles; use it when the start tier and a step-down are all you need.
- **Log.** Each transition reports its kind, tier, frame count and `worst_us`. For an unmap, `capture_us` measures the separate snapshot. Compare `wait_ms` (queued until first frame), `max_gap_ms` (longest interval between callbacks, including the final one) and `elapsed_ms` (animation clock) to distinguish a late start from slow output frames. The counters include `frames_with_motion` and `frames_scheduled`.
- **Zero at rest.** No timer. A frame is requested (`wlr_output_schedule_frame`) when a transition starts and, after each frame, only while a picture is still moving on that output. `motion_frame_begin` returns at once when there is no picture and no view waiting for its first one (a count), so a frame at rest does not walk the views.
- **Known limits.** Pictures are at layout pixels, not the output's scale (soft on a scaled output while moving). Decorations are hidden for the length of a transition, so a titlebar click in the first 200 ms of an open goes to nothing. Popups are not in the picture. A window on an output with no `wlr_output` is cut. Not seen running: the black-corner fix (finding 3 of the review) and everything else in the list "What a machine test must still show" in the PR.

## First light 7: window choreography (#1724)

`yantrik-motion.patch` now carries the First light motion score (`design/first-light-2026-12-13/DESIGN.md`, "Motion score" and "What labwc already does and what must change", items 1 and 2).

### Timings, old and new

| Transition | Before | Now | Curve now |
|---|---|---|---|
| Open | 200 ms | **320 ms** (grows from the object's rectangle, else the dock icon, else its own centre at 92 %) | Travel `(0.2, 0, 0, 1)`, as before |
| Close | 200 ms | **260 ms** (into the dock icon) | Travel |
| Minimise | 260 ms | 260 ms | Travel |
| Restore | 260 ms | 260 ms | Travel |
| Box change (maximise, snap, restore size, fullscreen) | 180 ms | 180 ms | **Arrive `(0.16, 1, 0.3, 1)`**, was Travel |
| Focus (a visible window coming forward) | 240 ms rise | **immediate** | none |
| Drag-resize | direct | direct | none |

The curve table in `motion-core.c` holds Travel, Arrive, Vista and Trace (the score's four window-relevant curves; Feedback is the kit's). Each kind of transition names its curve (`motion_kind_curve`), so the compositor and the kit read one table. `t/motion.c` pins every duration, curve, and the poses.

Ordinary focus changes raise the actual window immediately on every tier (#1795). A launch from an offered origin still uses the open transition.

### Opening multiple apps (#1795)

On the first map of a floating Yantrik app under the cascade policy, labwc caps the requested size at 78% by 82% of the usable output, subject to minimum sizes. The first four positions leave a strip of each earlier window exposed. The fifth wraps. Moving or closing windows frees positions. Child dialogs, fixed sizes, initially maximised or fullscreen apps and other placement policies keep their normal behaviour.

Run `packaging/labwc/test/placement.sh` as an ordinary user with the patched compositor, foot, wlrctl, wlr-randr and Python 3. It checks four floating clients of mixed sizes on each of two headless outputs in succession and returns focus to the first.

### The launch origin

Wire format (`protocols/yantrik-launch-origin-unstable-v1.xml`, interface `zyantrik_launch_origin_v1`, version 1):

- request `offer(serial: uint, app_id: string, output: wl_output, x: int, y: int, width: int, height: int, scale_120: uint, ttl_ms: uint)`: output-local logical pixels from the output's own corner, the scale the object was drawn at in 120ths (120 is 1.0), and a life of 50 to 2000 ms;
- events `accepted(serial)` and `refused(serial, reason)`; reasons `bad_app_id`, `bad_bounds`, `bad_scale`, `bad_ttl`, `bad_output`, `locked`, `throttled`, `not_trusted`. Nothing is reported when an origin is used or dropped, so the issuer learns nothing about which windows exist;
- `destroy`.

Rules (`motion-core.c`, tested in `t/motion.c`): one origin per target app (a second offer replaces the first); at most 8 held, the oldest dropped; **consumed once** by the first map or focus of a window of that app and then discarded, used or not (a restore takes and drops it: a restore comes from the dock; so does a window on another output); gone at expiry, and cleared by a lock, an inactive session, a reconfigure and the loss of its output. It never replaces the minimise target: `away_pose` reads the dock rectangle only. The picture that travels from an origin takes no input (`point_accepts_input` is false) and ends as a cut at the first button press, key press or when the person takes hold of the window (`motion_input`, `cursor_process_button_press`, `keyboard_key_notify`, a grabbed view in `motion_frame_begin`).

Who may issue one (a security note). Not a path, a pid or a name: those say what a process looks like, not who made the connection (a process can connect, fork and exec the trusted program; start it with its own `LD_PRELOAD`; or bind-mount its own file over the trusted path in a namespace, and each of those passes a `/proc/<pid>/exe` check). labwc makes the connection itself, as it does for the window locator:

1. For the startup command (`-s`) labwc creates a socketpair, makes the `wl_client` of one end (`launch_client_at` in `launch-client.c`) and passes the other end to the command as `WAYLAND_SOCKET`, on descriptor 9. That one `wl_client` is the only one the global is offered to (the registry filter), bound by (checked at bind) and accepted from (checked at every offer, by pointer comparison). No file, program name, pid or environment variable decides anything, so there is no rc.xml list: `<yantrik launchOrigin>` is gone.
2. The trust ends when that connection closes and is never given again. A shell started again without labwc has no such socket, so it gets no global: launch origins stop and nothing else breaks. An offer from a connection that is not (or no longer) the trusted one is answered `refused(not_trusted)`; it is never a protocol error, which would disconnect the client.
3. If labwc cannot start the command on its own socket it starts it as it always did (`spawn_async_no_shell`): the shell comes up, with no launch origins.

How the session carries it. `yantrik-session` runs `labwc -s '/opt/yantrik/bin/yantrik-shell /opt/yantrik/config.yaml'` (not the shell itself), so the socket is first the supervisor script's. `yantrik-shell` hands it to the first `yantrik-ui` it starts (`WAYLAND_SOCKET=9`), closes its own copy of descriptor 9 at once (so no later program it runs inherits it) and removes `WAYLAND_SOCKET` from the environment of every restart. **A shell the supervisor starts again after a crash gets no trusted connection and no global**; the next login (labwc started again) gets a new one. What restarts the shell today is `yantrik-shell` itself (a crash, or a deploy's `kill`), never labwc.

The descriptor goes no further. libwayland-client sets close-on-exec on `WAYLAND_SOCKET` and removes the variable when it takes it, and the Rust `wayland-client` the shell uses does the same (not confirmed here: no cargo sources were available offline, so this is the ISO run's to show, and the shell's tests only cover its own spawn paths); the shell's own spawn paths (`mind_view.rs`, `mind_agent_terminal.rs`, `mind_view_close.rs`) remove `WAYLAND_SOCKET` for what they start, and tests there keep it so.

**Which connection will call `offer`.** The one that takes `WAYLAND_SOCKET` first: `Connection::connect_to_env()` uses it on its first call in the shell process, and later calls connect to `WAYLAND_DISPLAY` as ordinary, untrusted clients. Today that first connection is winit's (Slint's window), or `toplevel_watch.rs`'s if that runs first, and neither calls `offer`: no client does yet. The first client that does must be made the process's first `connect_to_env`, or take the socket explicitly and give winit a connection of its own. A second connection of the shell (layer-shell, foreign-toplevel) is untrusted and its offers are refused. That is follow-up work in the shell, not done here.

What an offer can do is bounded as well: it changes where a picture labwc was going to draw anyway begins; it names no window and returns nothing about any. **Limits, plainly:** code running inside the shell can forge an origin, and so can anything the shell hands the descriptor to. A Mind or any program the person starts connects some other way, is never offered the global and cannot bind it. The picture is still made at layout pixels, so `scale_120` is validated and kept but not yet used to capture at physical scale.

### Keeping the desktop visible (#1790)

The startup connection must belong to Slint's window. A protocol listener
in the shell can share that display using a separate event queue. Taking
the inherited socket first would leave the desktop on an ordinary connection.
A shell restarted without the inherited socket has no trusted identity.

Super+Down checks `canIconify` on the root view. The compositor repeats
that check in `view_minimize` for the window menu, client requests and
foreign-toplevel requests. A refusal logs `shell: refused minimize of trusted startup view`.
An ordinary client can use the same title and still minimise.

Run `packaging/labwc/test/shell-minimize.sh` as an ordinary user with
patched labwc, foot, wtype and wlrctl on PATH. It launches a private
headless compositor and uses two foot clients with the same title.

### Every picture clears

All the ways a picture ends early go through one door, `clear_ghosts` in `motion.c`, whose rules are the table `motion_clear_effect` (tested for every reason): every one destroys the picture and makes the real window solid with its decorations back. Reasons: unmap (a coming-forward picture is ended and the close starts from the real window), inactive session (`output_frame_notify` and the session's `active` signal; every output and every waiting origin), failed capture (`snapshot` returns nothing: the window is just there, a cut), output loss (`output_destroy_notify`, an unusable output, no scene output; that output's pictures and its origins), lock (`handle_new_session_lock`; everything, origins included), reconfigure (`reload_config_and_theme`; everything), first interaction (travelling pictures only; origins waiting for a window stay), tier off, shutdown. A view waiting for its first picture stops waiting.

### The CPU tier

`off` makes every kind a cut (`motion_tier_runs`). `fade` (reduce motion) keeps the fades of open, close, minimise and restore and cuts a focus and a box change; `plain` and `full` also animate size changes. **What the pixman default does today:** with a pixman renderer `auto` starts at `plain` (`motion_start_tier(false)`), which still moves a picture, and the governor steps it down to `fade` and then `off` only after three transitions in a row cost over 16 ms each (none counted in the first 20 s). It is a start, not a promise. The shell can ask for less: it writes a tier name to `$XDG_STATE_HOME/yantrik/motion-request` (labwc reads it with the reduced file, at most once a second, and never goes above it). `wire/motion.rs` writes `off` there when it is told the machine is the slowest (a CPU renderer whose full repaint costs 96 ms or more; `YANTRIK_MOTION_REPAINT_MS` carries a measurement, because the shell has no measuring governor of its own yet) and removes it otherwise.

### Reduced motion

One file, `$XDG_STATE_HOME/yantrik/motion-reduced` (`yes`/`no`; labwc reads it, and `motion-request`, with `open(O_RDONLY|O_NONBLOCK|O_NOFOLLOW|O_CLOEXEC)`, `fstat` saying a regular file, and one `read` of at most 32 bytes, so a FIFO, a link or a huge file in the person's folder cannot hang or fill the compositor: `motion_read_small_file`, tested): the shell reads it at start and sets `MotionPrefs.reduced` (`wire/motion.rs`), and `set_reduced` writes it and runs `labwc --reconfigure` on a worker; labwc reads the same file (and rc.xml's `reduced="yes"`) and runs every transition as `fade` at most. There is still no settings screen that calls `set_reduced`: that is #1623.

### How Y proves it

- **Frame counters.** labwc prints a line on every `--reconfigure` and when it ends: `motion: counters frames_with_motion=… frames_scheduled=… open=… close=… minimize=… restore=… box=… focus=… cut=… origins_used=… origins_dropped=… tier=…` (INFO; see "Where the lines go"). A still desktop must show the same `frames_scheduled` between two reconfigures.
- **CPU tier on test VM 541.** Install the build, write `off` to `$XDG_STATE_HOME/yantrik/motion-request` (or `YANTRIK_MOTION_REPAINT_MS=120` for the shell), run `labwc --reconfigure`, open an app, switch focus and maximise: `open=0 focus=0 box=0` and `cut` unchanged, `tier=off`. Remove the file and reconfigure: `tier=plain` (pixman's default), the three counters rise by one per action.
- **GPU tier on the Mac mini**, only with the owner's permission: the same sequence with `tier=full`, `frames_with_motion` about 19 for an open (320 ms at 60 Hz), 0 for an ordinary focus change, and an open from a paper preview with `origins_used` up by one and `origins_dropped` unchanged.

Revision 13 has a [pixman baseline on 541](https://github.com/yantrikos/yantrik-os/issues/1769#issuecomment-7793441096). Repeat that walk for revision 14. CI runs the standalone motion core tests because the Debian package builds with `nocheck`.

## Reading a hidden Mind View (#1816)

The nested compositor waits for a frame callback from the outer desktop. When its
window is minimized or completely covered, normal scene updates can skip it.
One capture may get the last frame and the next can wait forever.

Revision 18 adds a one-shot timer to the Mind View toplevel. At first map its
app ID and title must match and the Wayland peer's executable must be the same
file as the running compositor. A commit with a pending frame callback sets a
250 ms deadline. If the normal frame already answered it, there is nothing to
do. The timer never raises or restores a window and does no work at rest.
A stuck Mind View capture still stops after five seconds with a retry hint.

Run `bash packaging/labwc/test/mind-frame.sh /path/to/libyantrik_mind_view_title.so`
as an ordinary user with the patched labwc, grim and wlrctl. It creates its own
headless desktop and nested display. On the VM, repeat with a browser page
open, both minimized and fully covered. Check that the page is legible and
the keyboard stays with the person.

## Opening an app beside chat (#2059)

The shell requires version 5 of the private launch-origin interface for `beside_chat(app_id, right)` and `focus_chat()`.
Version 6 adds `chat_inset(right)` so clicks and the voice key use the current panel width after a drag. Existing windows stay in place.
Version 7 adds open_chat(right) for Super+K. It leaves a clear strip alone, otherwise fitting the focused normal app on the same output beside chat. The shell stack hands the keyboard back on close.
The startup client gives the compositor the width to leave free on the right
in logical pixels. The next matching normal window can come forward without
taking the keyboard from the focused shell. A dialog still gets normal focus.
There are eight slots, each good for one use within five seconds. A dock
launch cancels the app's slot. Closing chat, clicking, locking or leaving the
session clears the offers. Older compositors keep their normal placement.

Run `bash packaging/labwc/test/chat.sh` with the patched labwc on PATH, a C
compiler, Wayland development files and wayland-protocols.
The test includes the MIT-licensed virtual pointer XML from wlr-protocols
(as shipped with wayland-protocols-wlr 0.3.10). Set `WLR_POINTER_XML` to
try another copy. The private headless compositor checks two launches,
clicks between the windows, maximization
after chat closes, and an ordinary launch of the same app taking focus.
The voice key returns the keyboard without raising the shell only when all windows above it on that output leave chat visible. The volume indicator never takes the keyboard.
An untouched fullscreen or maximized app returns to its previous state at chat close.
Revision 26 also restores the position and size of an ordinary window moved by Super+K.
Revision 27 remembers an edge or region snap and preserves the floating size
for a later unsnap. If the app takes longer than 100 ms to answer, closing
chat still supersedes the requested resize. A second Super+K after a manual
move uses the new position when it needs to move the window again.
Revision 28 accepts a focus change while the app is still answering that resize.
Leaving fullscreen or maximized mode after chat restores the earlier floating box.
The initial reply may round a terminal to whole cells. A later move, resize, snap,
minimize, maximize or display change cancels restoration. A window first launched
beside chat keeps its placement. The private protocol stays at version 7.
The probe also checks a moved window, a dialog and a terminal that rounds its dimensions to whole cells. A click keeps them visible if they leave the chat area clear.
An explicit move or resize keeps the new geometry. An offer only applies on
the focused shell’s output and reserves at least 420 logical pixels.

## The voice key goes down and comes up (#1952)

Revision 19 raises the launch origin protocol to version 3, so the shell can hold the push-to-talk key (Super+Shift+Space) instead of only hearing it let go. Two events, each with `monotonic_ms`: `voice_down` and `voice_up`. A shell that bound version 2 gets the one `voice` event at the release, as before, and no down or up; one that bound version 3 gets down and up and no `voice`. The shell binds 2 to 3 (`crates/yantrik-ui/src/voice/shortcut.rs`), so a version 2 compositor still works with a new shell. Both copies of the protocol file carry the same bytes.

- **Down** is sent when the bound combination is pressed on a physical keyboard, to the startup client only (`lo->trusted`, a client that bound version 3). Nothing else changes about who may know: the global is still offered to that one connection, the `must_be_the_shell` rule and the physical-key check are untouched, and no other client sees the key (press and release are still swallowed).
- **Up always follows a down**, once: when the key, or Super or Shift of the combination, is let go (whichever comes first); when the session locks (sent at the lock, the one thing a lock lets through; no down is sent while locked); when the session goes inactive; when the keyboard that began it is removed or the last physical keyboard goes; on `labwc --reconfigure`; and at shutdown while the client is still connected. A lost client forgets the hold and nothing is sent.
- **Nothing else sends anything**: key repeat (labwc's own repeat presses are told apart), a second press while held, a virtual keyboard (it cannot begin a hold or end one), a keyboard other than the one holding.
- The rule is `src/voice-key-core.c`, which has no wlroots in it, so every way an up must come is a test: `t/voice-key.c` (`meson test test_voice_key`). `keyboard.c` only reports key press (a keybind with the `YantrikVoice` action), key release and modifier changes; `launch-origin.c` delivers.
- `config/labwc/rc.xml` keeps `<keybind key="W-S-space" onRelease="yes">`: an older labwc runs the action at the release (version 2's one event), and a labwc with this patch finds the binding by its action, so the same file means the same on both. The action still sends the version 2 `voice`; the down and up do not depend on it.
- To see it, run `bash packaging/labwc/test/voice-key.sh` as an ordinary user with the patched labwc, gcc with the Wayland and xkbcommon headers, and (for the lock case) swaylock. It runs labwc headless, a second labwc nested in it as a window, and `test/voice-probe.c` as the nested labwc's startup client; `test/voice-keys.c` types real evdev codes into the outer one through a virtual keyboard (wtype's own keymap is read wrongly by a nested labwc), so the nested labwc sees a keyboard of the wayland backend (physical to it). Cases: a tap, a 1.8 s hold across key repeat, Super or Shift let go first, another modifier added, a different combination, a virtual keyboard on the nested compositor itself (nothing), reconfigure while held, lock while held, shutdown while held, and a version 2 client. It does not show a libinput keyboard (no `/dev/uinput` in a build container), a VT switch, or a keyboard unplugged mid-hold; those are the unit tests.

## Building

`build-deb.sh` needs a clean Debian 13 (CI's container, or a chroot) with `deb-src`: on a machine that already has Yantrik's labwc installed apt's candidate is our own build and the script stops with "labwc's binary 0.8.3-1yantrik<N> is not built from the source apt fetched (0.8.3-1)".

## Shared by both patches

- `launch-client.c`: labwc launches a configured command itself on a socket it created (`WAYLAND_SOCKET`). The `wl_client` on labwc's end is that program by construction, whatever its pid or name, so a global can be offered to it alone (the global filter in `server.c`). Each user keeps its own relaunch policy (at once when it exits, at most once every 5 s).
- `scene-capture.c`: a picture of one window, rendered offscreen from the window's own scene subtree (never what overlaps it, never its decorations), averaged down 2×2 when it shrinks by 2 or more, handed over in a sealed memory file.

Both were moved out of the first patch unchanged when the locator came; every other hunk of that patch is byte-for-byte the reviewed one.

## What the switcher patch does

- `<windowSwitcher renderer="command">` (read when labwc starts; adding or removing it takes a labwc restart): labwc launches that command itself and offers `zlabwc_window_switcher_renderer_v1` to that one client only. No other client can bind it.
- labwc keeps the session: the chord, the order (`get_next_cycle_view`), the selection and the commit when Alt comes up (`end_cycling`). The renderer is told `session_start`, the windows and `windows_done` (again only when the list changes), `selected`, `key` (text keys no keybind took: every binding still runs during a session) and `ended`. It may `ack` a session and ask to `select` a window in it. It can never commit, focus or raise.
- The renderer acks a session it is going to draw. With no ack within 300 ms (the renderer hung before acking, or died), labwc draws its own OSD for that session, exactly as stock labwc does, and ignores a later ack. A renderer that dies after its ack is covered too: labwc falls back when its connection closes, and launches it again at once (at most once every 5 s). labwc does not tell the renderer that it fell back, so `yantrik-switcher` acks when its stack goes up, before the first frame, and leaves a session alone that is too old to ack in time (`crates/yantrik-switcher/src/handover.rs`). Acking after the first frame put both on the screen whenever that frame took longer than the wait. What this gives up: a renderer that is alive after its ack but gets no frame on the screen shows nothing for that session, where labwc's list used to come up; Alt coming up still switches. A session over before the renderer draws (a quick Alt+Tab) shows nothing.
- A stock labwc ignores the `renderer` attribute, so `config/labwc/rc.xml` is the same for both.

## What the locator patch does

- `<yantrik locator="/absolute/program" private="app ids">` (read once, when labwc starts; a later `--reconfigure` does not change it): labwc launches that program itself and offers `zyantrik_window_locator_v1` to that one client only.
- labwc starts it only when (otherwise it logs why and leaves the locator off):
  - every rc.xml it read was root's and writable by no one else, in a folder that is too, checked on each file as `rcxml_read` opened it (so a file swapped after the read does not count);
  - the command is one absolute path, with no arguments, to a program that is root's alone in a folder that is root's alone (links followed: the real file and folder are checked), and it is checked again at every launch;
  - `private` names at least one app id (fail closed: a locator with no private list does not start).
- The client is started with a short list of variables (`HOME`, `USER`, `LOGNAME`, `LANG`, `LANGUAGE`, `LC_*`, `TZ`, `XDG_RUNTIME_DIR`, `XDG_SESSION_TYPE`, `XDG_CURRENT_DESKTOP`, `DBUS_SESSION_BUS_ADDRESS`, a fixed `PATH`), not labwc's whole environment, which can come from files the person writes.
- Its own connection is offered only an allow list (`window_locator_global_allowed`), not everything but a deny list, so a protocol labwc gains later is closed to it until someone adds it with a written reason. The list, each with its reason in the code: `wl_compositor`, `wl_shm` (its own surfaces, in shared memory), `wl_seat` (keys and pointer for its own surfaces), `wl_output`, `zwlr_layer_shell_v1` (the seed and the bubble), `wp_viewporter` (what `yantrik-switcher` uses), and the locator. Not offered, among others: `xdg_wm_base` (no part of the design needs it; it would let the client map ordinary windows), virtual pointer or keyboard, input method, foreign toplevel (either), screencopy, dmabuf export, data control, session lock, `wl_data_device_manager`, `wp_fractional_scale_manager_v1`, `wp_cursor_shape_manager_v1`: it cannot fake a gesture, list or raise windows, or take a picture another way.
- A window with **no app id** is private (fail closed): nothing on the list can name it. The shell's own window (title "Yantrik OS") declares none, and it carries the sign-in, vault and approval secrets.
- The person's gesture is checked here, not left to the client:
  - `at(x, y)` is answered with a window only while a pointer button is held that was pressed on one of the client's own surfaces (the drag begun on the Y; a button held in another app does not count), every press of the drag and every pointer motion or cursor warp during it came from a physical pointer, and the point is within 8 px of the cursor. Every pointer made through `zwlr_virtual_pointer_v1` is marked `input->is_virtual` (`new_virtual_pointer`, `seat.c`), `cursor_button` tells the locator whether the pressing device was physical (`window_locator_press_begin/end`), and `cursor_process_button_press` records it (`window_locator_press_note`: the first button down starts the drag; a later virtual press makes the whole drag not physical). Motion is checked too: `preprocess_cursor_motion` calls `window_locator_motion_note` before the cursor moves, and a motion from a virtual pointer (or a device with no input record) while a button is held makes the whole drag not physical, so a virtual `move` cannot steer a physical hold. The cursor warps labwc makes itself (a pointer constraint's cursor hint, `WarpCursor`, `desktop_focus_output`, the clamp in `output.c`) call `window_locator_cursor_jumped` first, which does the same. Which buttons are held is the locator's own count and the only one the gate and `capture` read (`window_locator_press_note`, `window_locator_release_note` on every release including the tablet tip, `window_locator_device_gone` from `input_device_destroy`, which also makes the drag not physical; at most 32 entries, more makes it not physical), not wlroots' `button_count`, so a device that goes away with a button down cannot leave a stale count that makes the next press look like a later one. A touch or tablet press or motion counts as physical (`cursor_emulate_button`, `cursor_emulate_move` and the tablet motion handler do not pass through `preprocess_cursor_motion`): labwc turns it into the same pointer press (`cursor_emulate_button`, the tablet tip handler) and makes no virtual touch or tablet device. A drag that was not wholly physical is answered `none` with `not_physical` (`no_gesture` to a client that bound version 1) and logged at most once a second (`window locator: at refused: the drag was not wholly physical`). Limit: `at` names what is under the cursor at that moment, and a client can still change what is there without moving the cursor (mapping or raising its own window, or locking or confining the pointer as the active view); the person sees the result, but labwc does not refuse it;
  - `focused()` only within 2 s after the `YantrikLocate` action ran (bound to Super+Y), once; the action also sends the client `armed`. The action counts only when it ran from a keybind matched on a keyboard that is not virtual (`keyboard->is_virtual`, via `window_locator_key_begin/end` around `actions_run` in `keyboard.c`); from a menu, a mousebind, a window rule or a virtual keyboard it is refused and logged (at most once a second). Nothing is sent for a menu, mousebind or window rule. A virtual keyboard sends the client a `refused` event with `virtual_keyboard` (version 2; the reason and nothing else, at most once a second like the log) so the client can say why. A keybind released on another keyboard counts only if it was also matched on a physical one (`cur_keybind_physical`). A uinput device would count as physical; on this OS `/dev/uinput` is root-only (0600), so the desktop user cannot make one;
  - otherwise the answer is `none` (`no_gesture`). Version 2 (1yantrik8, #1479) says why in those two cases only, and every other refusal is unchanged: `none_reason.not_physical` for the drag, the `refused` event for the key. `wl_resource_get_version` gates both, so a client that bound version 1 gets exactly what it got before. Neither path names or describes a window. labwc cannot tell a remote desktop server from a program faking the gesture, so `yantrik-y` says one line for both.
- `at` names the topmost window drawn at the point (decorations and popups count) on the workspace the person is on. The client's own surfaces are looked through, so its drag overlay does not hide the window under it. Anything else drawn on top there (another client's panel, dock, popup or overlay, even one that lets clicks through; a menu; the lock screen) answers `none`.
- `capture(id, max_w, max_h)`: a picture of the window (16..2048 a side, never larger than the window), only of the window the most recent answer named, within 2 s, once per answer, and for an `at` answer only after the button is released (the drop; `still_dragging` before), so it inherits the gesture. Every picture, and every refused picture of a private window, is logged by labwc (app id with control characters replaced, size, no title), at the level it writes by default.
- A window whose app id is on `private` is named with an empty title and the `private` flag, and never pictured.
- At most 120 answers and 2 pictures in each one-second window. Nothing is answered while the session is locked, and `YantrikLocate` does nothing then.
- What it is not: both gestures are enforced against labwc's virtual keyboard and pointer, but labwc still offers screencopy to every other client outside a security context, and anything below labwc (a uinput device, root-only here) is physical to it. The gesture rule holds the launched client to the person's action; it is not a boundary against code running as the person (#414, #476). And all of it assumes labwc itself was started from root's files (`yantrik-session` with `-C /etc/yantrik/labwc`): a labwc started from the person's own profile runs whatever that profile says.

## Tested

### Switcher (19 Oct 2026, VM 520, labwc 0.8.3)

- With `test/switcher-probe.c`:
  - only the launched renderer is offered the global; a client started by hand is not;
  - hold and release commits;
  - a quick tap commits;
  - Escape cancels;
  - a typed key is forwarded and `select` is honoured;
  - with no ack, labwc's OSD appears after 200 ms;
  - a killed renderer is relaunched on the next session.
- With `yantrik-switcher`:
  - the first frame is drawn 121 ms into the session;
  - a quick tap draws nothing;
  - Tab moves the stack.

### Locator, round 1 (23 Nov 2026, VM 542, nested in the desktop session)

Two `foot` windows, A (red) mostly under B (blue). These ran before the gesture rule existed; the hit test, picture and limit results still hold for the code below.

- a probe started by hand is not offered the global; `at` names B where B overlaps A, A on A's title bar and where only A shows, and `none` on empty desktop;
- A's picture is 100% red and 0% blue, though B covers most of A; a picture asked bigger than the window comes back at the window's size; the file is sealed (`0xf`) and cannot be mapped writable;
- a second picture on the same answer, and one 2.5 s after it, are refused (`not_located`); a third picture in one second is refused (`throttled`); 120 answers a second are given and the rest answered `throttled`;
- a killed probe is launched again within 1.5 s.
- With `test/switcher-probe.c` on the shared code: a session is told and acked and its selection follows; Escape cancels it; with `/tmp/switcher-probe-capture` the picture of A is 240×170, byte mean 111.8 (pure `#c00000`); a killed renderer is launched again.

### Locator, round 2: gesture, trust, private (23 Nov 2026, VM 542, nested)

- Not started, with the reason in labwc's log, when: the rc.xml is the person's; `private` is missing; the program is the person's; the program is not an absolute path.
- Started from a root-owned rc.xml with `private="probe-p, gcr-prompter"` and `W-y` → `YantrikLocate`, with A, B and a green window P (`probe-p`):
  - `focused` with no Super+Y: `no_gesture`. After Super+Y: `armed`, then the window; a second `focused`: `no_gesture`. Super+Y, 2.5 s, `focused`: `no_gesture`;
  - P is named with an empty title and `flags=1`; its picture is refused (`private`);
  - `at` with no button held: `no_gesture`. Button held (virtual pointer) at 600,400: the window at the cursor, and 5 px off; 40 px off: `no_gesture`. After release: `no_gesture`;
  - pictures follow a held-button answer, and each is in labwc's log (`picture of window 2 (app_id probe-b), 300x213`);
  - with the probe's own full-screen overlay up, `at` still names the window; with another client's full-screen overlay that lets clicks through, `at` answers `none`; after it exits, the window again;
  - locked: `at`, `focused` and `capture` are refused (`locked`), and Super+Y sends no `armed`.

### Locator, round 3: the drag must begin on the Y (23 Nov 2026, VM 542, nested)

- A button pressed on B (another app) and held at the cursor: `at` answers `no_gesture`, and nothing can be pictured.
- A button pressed on the probe's own overlay and held at the cursor: `at` names B and a picture follows; after release, `no_gesture`.
- Super+Y still answers once.
- The program given as a link: a link to the person's file is refused; a link to root's file starts.

### Locator, round 4: environment, withheld protocols, the drop (23 Nov 2026, VM 542, nested)

- A command with an argument (`/tmp/loc/locator-probe --extra`) is not started.
- With `LD_PRELOAD` and a marker variable in labwc's environment (its `environment` file), the locator's environment holds only `HOME LANG LOGNAME PATH USER WAYLAND_SOCKET XDG_CURRENT_DESKTOP XDG_RUNTIME_DIR`; the switcher (unchanged) still gets both.
- The launched locator is offered none of the nine withheld protocols, and cannot move the pointer; a client started by hand is offered all nine.
- A second client's virtual pointer presses on the locator's overlay and holds: `at` names the window, `capture` is refused (`still_dragging`); after the release, the same answer gives the picture. A press begun on a window: `no_gesture`.
- A refused picture of the private window is in labwc's log (`refused a picture of private window 1 (app_id probe-p)`), as is each picture.

### Locator, 1yantrik7: the drag must come from a physical pointer (#1466)

Not run on a machine yet: wlroots 0.18 was not reachable where this was written, so labwc was not compiled there (CI's `build-deb.sh` builds it). The patch applies to labwc 0.8.3 after the switcher patch with no fuzz. How to check on a VM (nested labwc, or QEMU with a real pointer):

- virtual press: start the probe, then `move X Y`, `press`, `at X Y` (X Y on the window): the probe logs `none no_gesture`, and labwc's log has one `at refused: the drag was not wholly physical` line (not more than one a second); `release`;
- physical press: `overlay on`, press the real pointer on the overlay and hold it over a window, then `at X Y`: the probe logs the window; after the release, `no_gesture`;
- mixed: hold a virtual `press` first, then click the real pointer on the overlay while still holding: still `no_gesture`;
- mixed, motion: press and hold the real pointer on the overlay, send a virtual `move` (a small one is enough), then `at X Y` with the cursor at X Y: `no_gesture`, and the same log line. After releasing everything, a fresh physical hold answers again.
- mixed, warp: press and hold the real pointer on the overlay, have the focused test client lock the pointer with a cursor-position hint and then destroy the lock (labwc warps the cursor to the hint), then `at X Y` with the cursor at X Y: `no_gesture`, and the same log line. After releasing everything, a fresh physical hold answers again;
- device removed: hold a physical drag on the overlay, remove that pointer (unplug it, or destroy it in the nested session), then `at X Y`: `no_gesture`;
- pen: tap with a tablet tool, then send a virtual `move` with no button held, then start a physical hold on the overlay: `at X Y` answers (the tip release was recorded, so the list was empty).

### Locator, 1yantrik8: say why a gesture was refused (#1479)

Not run on a machine yet, and labwc was not compiled where this was written (no wlroots 0.18 there; CI's `build-deb.sh` builds it in a Debian 13 container). The patch applies to labwc 0.8.3 after the switcher patch with no fuzz, and the only libwayland call added is `wl_resource_get_version`. How to check on a VM:

- virtual press, version 2 probe: `move X Y`, `press`, `at X Y`: the probe logs `none reason=not_physical`, and labwc's log has the one `at refused` line. A probe that binds version 1 logs `no_gesture`;
- every other `none` is unchanged: no button held or a button pressed in another app: `no_gesture`; locked: `locked`; over 120 a second: `throttled`; `focused` with no Super+Y: `no_gesture`;
- virtual keyboard: a client that sends Super+Y through `zwp_virtual_keyboard_v1` (wayvnc does): the probe logs `refused reason=virtual_keyboard` and no `armed`; held down, at most one `refused` a second. A version 1 probe logs nothing;
- Super+Y from a physical keyboard: `armed` and a `focused` answer, as before; Super+Y from a menu or a mousebind sends nothing at all;
- locked: no `refused`.

Rounds 2 to 4 above used `press` on the virtual pointer to hold the button; with this revision that gives `no_gesture`, so those `at` checks need the real pointer.

### Locator, 1yantrik9: the refused event has its own rate limit (#1483)

The `refused` event keeps its own once-a-second timestamp (`refused_ms` in the locator), apart from the log line's, which the menu, mousebind and window-rule refusals share. Before, a menu or mousebind refusal in the second before a virtual Super+Y used up the shared slot and the event was not sent. No new libwayland or wlroots call is used. The patch applies to labwc 0.8.3 after the switcher patch.

### Locator, 1yantrik10: the client event (#1498)

Version 3 adds `client(id, pid)`, sent just before the `window` event that names the same id, to a client that bound version 3. It is the **last** event of the interface: opcodes are positional, so a v1 or v2 client and a v3 compositor (or the reverse) keep reading `none`, `picture`, `capture_failed`, `armed` and `refused` as before. `yantrik-y` pins those opcodes in a test (`locator::tests`). The revision is raised so that apt replaces 1yantrik9 on updated machines; without it the new `yantrik-y` would meet a v2 compositor and every window would read as pid 0 (title only).

What `pid` is, from `wl_client_get_credentials` on the window's surface client:

- an XDG window: the pid of the process that connected;
- an XWayland (X11) window: wlroots makes Xwayland's `wl_client` from a socket pair made in the compositor, so the pid is the compositor's own, not the program's. Nothing on a Yantrik surface has labwc's pid, so it matches nothing and the ask is title-only;
- a client labwc launched itself on `WAYLAND_SOCKET` (`launch-client.c`, `yantrik-y` itself): the compositor's pid as well;
- a view with no surface: 0.

To check on the VM (not run where this was written; labwc was not built):

1. `build-deb.sh` in Debian 13 compiles with no new warnings, and apt upgrades over 1yantrik9.
2. With `WAYLAND_DEBUG=1`, a v3 `yantrik-y` gets `client` right before `window`, same id. The v2 `yantrik-y` from `main` still handles `armed`, `none`, `refused` and `picture`. The new `yantrik-y` on a 1yantrik9 labwc still works, with pid 0 giving title-only.
3. XDG Calendar: the pid equals `pidof yantrik-calendar`, and the bubble says "Reading Calendar's own state".
4. **X11 window gives TitleOnly**: `xterm -class yantrik-calendar` with Calendar running. Record the pid (expected: labwc's); the answer is title-only.
5. A layer-shell panel under a drag: `none`. `yantrik-y`'s own surfaces: labwc's pid.
6. `foot --app-id yantrik-calendar` with Calendar running: title-only. `foot --app-id Yantrik-Email` (and `email`, `yantrik`, `shell`): title-only, no `app.describe` in the app logs. A program that rebinds `app-calendar.sock`: title-only.
7. A `SIGSTOP`ped Calendar: title-only within 2 s. A never-accepting `foo.sock` with a window of app id `foo`: the ask returns and the thread count of `yantrik-ui` stays flat over 20 asks.

## Not done yet

- The locator's client, `yantrik-y` (Y Anywhere phase 2b, #1459). `config/labwc/rc.xml` now carries `<yantrik locator="/opt/yantrik/bin/yantrik-y" private="...">` (the list, each entry with its source, is the comment above it) and `W-y` → `YantrikLocate`; until `yantrik-y` is installed there, labwc logs that it cannot start the locator and goes on. The client has to refuse to locate or capture while private mode is on.
- Round 5 (the allow list, the empty-app-id rule, rc.xml) has not been run on a machine: the patch was applied to labwc 0.8.3 and the tree checked, but wlroots 0.18 was not reachable where it was written, so labwc was not compiled there (CI's `build-deb.sh` does it).
- A machine check of Alt+Tab's hold-and-release commit on a real session (the nested runs could only cancel).
- Upstreaming: a generic version of the switcher hook is to be proposed to labwc (decided 18 Oct, #849).

### After shutdown

`server_finish` runs `motion_finish` before the clients are destroyed, and destroying them unmaps their windows. `motion_finish` sets `files.finished` and frees its pointers (set to NULL): from then on `motion_tier_now` is `off` and reads nothing, and the hooks (`motion_view_mapped`, `motion_view_will_unmap`, `motion_view_box_begin`, `motion_view_focused`, `motion_set_icon`, `motion_reconfigure`) return at once, so no file is read, no picture is taken and no close ghost starts after the shutdown clear. The decision is `motion_shell_files_finish` and `motion_tier_gate` in `motion-core.c`, tested in `t/motion.c` (no read after finish, every tier off, no kind of transition runs); the hooks themselves need wlroots and are proved only by the ISO build.

### Known gaps (recorded, not done here)

- Reduced motion is read at start only; there is no control for it yet (`set_reduced` has no caller): that is #1623.
- The CPU tier asks labwc for `off` only when `YANTRIK_MOTION_REPAINT_MS` is set, and nothing sets it: the shell has no governor of its own yet, so on the pixman default the effective tier stays `plain`. That governor is follow-up work.
