//! A live peak only, for the currently expanded row. No samples cross the
//! worker boundary. Closing the row invalidates even a queued frame.
use crate::{App, AudioRoutes};
use slint::ComponentHandle;
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static GENERATION: AtomicU64 = AtomicU64::new(0);

fn allowed(token: u64) -> bool {
    GENERATION.load(Ordering::SeqCst) == token
        && !crate::session_lock::lock_asked_or_up()
        && !crate::private_mode::is_on()
}

fn peak(bytes: &[u8]) -> f32 {
    bytes
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]).unsigned_abs())
        .max()
        .unwrap_or_default() as f32
        / 32768.0
}

pub(super) fn start(ui: &App, which: i32) {
    let token = GENERATION.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    ui.global::<AudioRoutes>().set_level(0.);
    if ui.get_current_screen() != 7 || !matches!(which, 1 | 2) || !allowed(token) {
        return;
    }
    let weak = ui.as_weak();
    let _ = std::thread::Builder::new()
        .name("settings-peak".into())
        .spawn(move || {
            let device = if which == 1 {
                "@DEFAULT_SOURCE@"
            } else {
                "@DEFAULT_MONITOR@"
            };
            let mut command = Command::new("parec");
            command
                .args([
                    "--raw",
                    "--format=s16le",
                    "--rate=8000",
                    "--channels=1",
                    "--latency-msec=50",
                    "--device",
                    device,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            yantrik_ipc_contracts::child_lifetime::die_with_parent(&mut command);
            if !allowed(token) {
                return;
            }
            let Ok(mut child) = command.spawn() else {
                return;
            };
            let mut bytes = [0; 4096];
            if let Some(mut pipe) = child.stdout.take() {
                if rustix::fs::fcntl_setfl(&pipe, rustix::fs::OFlags::NONBLOCK).is_ok() {
                    while allowed(token) {
                        match pipe.read(&mut bytes) {
                            Ok(0) => break,
                            Ok(n) => {
                                let value = peak(&bytes[..n]);
                                bytes[..n].fill(0);
                                if crate::timer_census::upgrade(
                                    &weak,
                                    concat!(file!(), ":", line!()),
                                    move |ui| {
                                        if allowed(token) {
                                            ui.global::<AudioRoutes>().set_level(value);
                                        }
                                    },
                                )
                                .is_err()
                                {
                                    break;
                                }
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                            Err(_) => break,
                        }
                        std::thread::sleep(Duration::from_millis(70));
                    }
                }
            }
            let _ = child.kill();
            let _ = child.wait();
            let _ =
                crate::timer_census::upgrade(&weak, concat!(file!(), ":", line!()), move |ui| {
                    if GENERATION.load(Ordering::SeqCst) == token {
                        ui.global::<AudioRoutes>().set_level(0.);
                    }
                });
        });
}

#[test]
fn full_negative_input_and_silence_are_bounded() {
    assert_eq!(peak(&[0, 128, 0, 0]), 1.);
    assert_eq!(peak(&[0, 0, 0]), 0.);
}
