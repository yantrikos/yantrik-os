//! Audio choices are sent by stable key. Do the lookup again on the worker
//! before changing anything, then show only the server's actual selection.
mod meter;

use crate::wire::settings::{audio_choice, remember_audio};
use crate::{App, AudioRouteRow, AudioRoutes};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::OnceLock;
use yantrik_os::audio::routes::{self, Route};

enum Request {
    Refresh,
    Select(String),
    Plug(String, String),
}

static WORK: OnceLock<SyncSender<Request>> = OnceLock::new();

fn send(request: Request) {
    if let Some(queue) = WORK.get() {
        let _ = queue.try_send(request);
    }
}

pub(super) fn refresh() {
    send(Request::Refresh);
}

pub(in crate::wire) fn wire(ui: &App) {
    let (tx, rx) = sync_channel(8);
    if WORK.set(tx).is_err() {
        return;
    }
    let global = ui.global::<AudioRoutes>();
    global.on_select_route(|key| send(Request::Select(key.into())));
    global.on_answer_socket(|key, choice| send(Request::Plug(key.into(), choice.into())));
    let weak = ui.as_weak();
    global.on_monitor(move |which| {
        if let Some(ui) = weak.upgrade() {
            meter::start(&ui, which);
            if which != 0 {
                refresh();
            }
        }
    });
    let weak = ui.as_weak();
    let _ = std::thread::Builder::new()
        .name("audio-devices".into())
        .spawn(move || {
            let mut last_socket = None;
            let mut last_input = String::new();
            while let Ok(request) = rx.recv() {
                let (mut inputs, mut outputs) = lists();
                let socket = routes::socket(&inputs, &outputs);
                let mut notice = "";
                let mut pending = false;
                let choice = match &request {
                    Request::Plug(key, answer)
                        if !crate::session_lock::lock_asked_or_up()
                            && socket.as_ref() == Some(key)
                            && matches!(answer.as_str(), "headset" | "headphones" | "leave") =>
                    {
                        if !remember_audio(key, answer) {
                            notice = "Could not save your choice.";
                        }
                        Some(answer.clone())
                    }
                    _ => socket.as_deref().and_then(audio_choice),
                };
                let mut target = None;
                if let Some(key) = &socket {
                    if choice.is_none() {
                        pending = true;
                    } else if last_socket.as_ref() != Some(key)
                        || matches!(&request, Request::Plug(..))
                    {
                        target = jack_target(
                            &inputs,
                            &outputs,
                            key,
                            choice.as_deref().unwrap_or_default(),
                        );
                    }
                }
                last_socket = socket.clone();
                if let Request::Select(ref key) = request {
                    if !crate::session_lock::lock_asked_or_up() {
                        target = inputs.iter().chain(&outputs).find(|r| r.key() == *key);
                        if target.is_none() {
                            notice = "That device is no longer available.";
                        }
                    }
                }
                if let Some(route) = target {
                    let expected = route.key();
                    let changed = route.select(|args| call("pactl", args).is_some());
                    (inputs, outputs) = lists();
                    if !changed
                        || !inputs
                            .iter()
                            .chain(&outputs)
                            .any(|r| r.active && r.key() == expected)
                    {
                        notice = "Could not switch devices. Check the connection and try again.";
                    }
                }
                let active = inputs.iter().find(|r| r.active);
                let key = active.map(Route::key).unwrap_or_default();
                if let Some(input) = active {
                    if key != last_input && !initial_level(input) {
                        notice =
                            "Check the microphone level. Automatic adjustment was unavailable.";
                    }
                }
                let changed = routes::capture_changed(&last_input, &key, true);
                last_input = key;
                let _ = crate::timer_census::upgrade(
                    &weak,
                    concat!(file!(), ":", line!()),
                    move |ui| {
                        if changed && ui.get_voice_active() && ui.get_voice_state() == 0 {
                            crate::voice::cancel(&ui);
                        }
                        let g = ui.global::<AudioRoutes>();
                        g.set_sources(rows(&inputs));
                        g.set_sinks(rows(&outputs));
                        g.set_microphone(current(&inputs).into());
                        g.set_speakers(current(&outputs).into());
                        g.set_socket(if pending {
                            socket.unwrap_or_default().into()
                        } else {
                            Default::default()
                        });
                        g.set_notice(notice.into());
                    },
                );
            }
        });
    refresh();
}

fn current(routes: &[Route]) -> &str {
    routes
        .iter()
        .find(|r| r.active)
        .map(|r| r.label.as_str())
        .unwrap_or_default()
}

fn rows(routes: &[Route]) -> ModelRc<AudioRouteRow> {
    ModelRc::new(VecModel::from(
        routes
            .iter()
            .map(|r| AudioRouteRow {
                key: r.key().into(),
                label: r.label.as_str().into(),
                active: r.active,
            })
            .collect::<Vec<_>>(),
    ))
}

fn jack_target<'a>(
    inputs: &'a [Route],
    outputs: &[Route],
    key: &str,
    answer: &str,
) -> Option<&'a Route> {
    let sink = outputs
        .iter()
        .find(|r| format!("{}:{}", r.source, r.port) == key)?;
    let port = match answer {
        "headset" => "headset-mic",
        "headphones" => "internal-mic",
        _ => return None,
    };
    inputs
        .iter()
        .find(|r| r.card == sink.card && r.port.contains(port))
}

fn lists() -> (Vec<Route>, Vec<Route>) {
    let list = |input| {
        let (what, default) = if input {
            ("sources", "get-default-source")
        } else {
            ("sinks", "get-default-sink")
        };
        let json = call("pactl", &["-f", "json", "list", what])?;
        let data = serde_json::from_str(&json).ok()?;
        let active = call("pactl", &[default])?;
        Some(routes::parse(&data, input, active.trim()))
    };
    (
        list(true).unwrap_or_default(),
        list(false).unwrap_or_default(),
    )
}

fn call(program: &str, args: &[&str]) -> Option<String> {
    const LIMIT: u64 = 1024 * 1024;
    let mut child = Command::new("timeout")
        .args(["-k", "1", "2", program])
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .spawn()
        .ok()?;
    let mut text = String::new();
    let read = child
        .stdout
        .take()?
        .take(LIMIT + 1)
        .read_to_string(&mut text);
    let status = child.wait().ok()?;
    (status.success() && read.is_ok() && text.len() <= LIMIT as usize).then_some(text)
}

/// Measure the actual combined capture and boost. Do not change another
/// source, infer gain from volume percent, or turn a microphone up.
fn initial_level(input: &Route) -> bool {
    let key = format!("checked:{}", input.key());
    if audio_choice(&key).is_some() {
        return true;
    }
    if input.alsa.parse::<u16>().is_err() {
        return true;
    }
    let read = |name| call("amixer", &["-c", &input.alsa, "sget", name]);
    let boost = if input.port.contains("headset") {
        "Headset Mic Boost"
    } else {
        "Internal Mic Boost"
    };
    let gain = read("Capture")
        .zip(read(boost).or_else(|| read("Mic Boost")))
        .and_then(|(capture, boost)| routes::trim_db(&capture, &boost));
    let Some(trim) = gain else { return false };
    if !remember_audio(&key, "yes") {
        return false;
    }
    trim == 0
        || call(
            "pactl",
            &["set-source-volume", &input.source, &format!("-{trim}dB")],
        )
        .is_some()
}
