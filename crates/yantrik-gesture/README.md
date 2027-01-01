# yantrik-gesture

Hands in the air (#1781, step 2, #1782): a service that reads the camera **only while gesture mode
is on**, finds hands with on-device models, and says **named gestures** over a private Unix socket.

    {"g":"pinch","x":0.42,"y":0.61,"t":18342}

* `x`,`y` are screen space 0..1, already mirrored. `pinch_drag` also has `"p":"start"|"move"|"end"`.
* Gestures: `point`, `pinch` (a click, sent when the fingers open), `pinch_drag`, `palm_hold`,
  `swipe_left`, `swipe_right`, `swipe_down`, `spread` (two hands).

## The rules, and where they are kept

| rule | where |
|---|---|
| Off until the person turns it on | the service does nothing until the **shell's control channel** sends `{"mode":"on"}`. Connecting is not turning on (`nothing_is_on_until_the_shell_says_so`) |
| Only the person's shell can turn it on | live capture runs only with `--control-fd N`: one end of a socket pair the shell made and inherited to the service. It has no path, so no other process of the same user (a mind, a script) can connect to it. Without it `serve` refuses the camera and takes only `--stream`. A bound socket (development, recordings) has one control channel, the first connection; a second client is dropped and heard from never (`a_second_client_cannot_start_capture_or_keep_it_alive`) |
| Control lost is off | the channel closing, or a write to it failing, ends the session: the camera closes, and an inherited channel ends the service (`an_inherited_channel_has_no_path_and_its_loss_is_off`, `a_failed_write_ends_the_session_and_closes_the_camera`). Another client staying connected keeps nothing alive |
| Camera only while on, zero at rest | `service.rs`: one worker thread exists only while on; `off` stops, joins and drops the camera. `tests/zero_at_rest.rs` counts threads and opens/closes. The service's own thread blocks in `poll(2)` with no timeout |
| Off is prompt and final | capture waits for frames in 50 ms slices of `poll(2)` and looks at the cancel flag between them, so a stalled camera cannot hold Off; the opener is given the flag and checks it before the device is opened. Gestures go through a gate that Off closes **before** it cancels, so none is delivered after `set_mode(Off)` returns (`tests/session.rs`: stalled camera, Off during startup, Off at several points of a pinch). One call cannot be cancelled: the kernel's `open()` of the device itself |
| The camera light follows the device | the control channel carries `{"camera":"opening"\|"open"\|"failed"\|"closed"}` (and `"why":"model"\|"device"\|"lost"` on `failed`)`` lines: `open` only once the models are loaded **and** the device is open (models load first, the device last), `closed` only after the device was released, `failed` with a reason from a fixed list (model load, device, unplugged/read error). The shell drives the camera light, and the "camera used locally, nothing sent" entry of "What left this machine", from these lines, and **ignores any gesture after `closed`** (the service delivers none, but the shell must not trust ordering it did not check) |
| No frames, no landmarks leave the process | the only writers are `Hub::send(&Gesture)` and `Hub::status(Status)` (`socket.rs`): a gesture is a name, a point and a time; a status is a state and a reason. `the_wire_carries_gestures_and_nothing_else` reads every byte a client receives. Frames are dropped inside `Tracker::track`; nothing writes them to disk. The `bench` command prints timings and the classifier's derived numbers for a still image; it no longer prints landmarks (`--dump` was removed) |
| Socket is the person's | directory `0700`, socket `0600`, peer checked with `SO_PEERCRED`. `another_user_cannot_connect` forks to `nobody` (when run as root) and fails to connect |
| A gesture is a pointer, not a key | the vocabulary has positions and names only; this crate has no approval handler. **Contract for step 3 (the shell):** a gesture-originated event carries its origin through dispatch and is never delivered to an approval card as a press. Allow takes a real pointer press and release on the same card; tests needed there: pinch over a card, drag released over a card, a card appearing between press and release, and a physical pointer press as the positive case |

## Build

    cargo build --release -p yantrik-gesture                       # classifier, socket, recorded streams: no model runtime
    cargo build --release -p yantrik-gesture --features ort,camera # + models (tract), ONNX Runtime, V4L2

`models` (tract) and `camera` (v4l) and `ort` are features, so the rest of the workspace compiles none of them.

## Run

    yantrik-gesture serve --control-fd N     # live camera (needs camera+models); N is the shell's inherited channel
    yantrik-gesture serve --stream FILE      # replay a recorded stream instead of a camera
    yantrik-gesture replay tests/streams/pinch.jsonl
    yantrik-gesture gen-streams tests/streams
    yantrik-gesture bench --image photo.jpg --size 320x240 --threads 1 --runtime ort|tract

## Tests (no camera)

`tests/streams/*.jsonl` are landmark streams generated by `synth.rs` (synthetic hands built from
numbers: no photo, no dataset; licence is the repository's), each with a `.expect` file of the
gestures it must yield. Typing is a synthetic 8 s stream, and `typing_makes_no_gestures` runs 30 more
seeds of 20 s (10 minutes) with one or two hands and finds none. These are synthetic: they show
the classifier does not fire on half-curled, tapping fingers; they are not a measurement of false
triggers on real typing, which needs a recording from a real camera.

See `models/README.md` for the models, their licences and sizes.
