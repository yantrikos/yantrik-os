//! The shell owns idle policy. No recognizer or microphone is opened by prefetch.
use std::io::{Read, Take};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use yantrik_os::SystemSnapshot;

const MIB: u64 = 1024 * 1024;
// A nominal 16 GB machine reports less after firmware and kernel reservations.
const LARGE: u64 = 15 * 1024 * MIB;
const START: u64 = 2560 * MIB;
const SMALL: u64 = 1024 * MIB;

#[derive(Clone, Copy, Default)]
pub(super) struct Room {
    total: u64,
    available: u64,
}

impl Room {
    pub fn read() -> Self {
        let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let bytes = |name| {
            info.lines()
                .find_map(|line| {
                    let mut fields = line.split_whitespace();
                    if fields.next()? != name {
                        return None;
                    }
                    fields.next()?.parse::<u64>().ok()?.checked_mul(1024)
                })
                .unwrap_or(0)
        };
        Self {
            total: bytes("MemTotal:"),
            available: bytes("MemAvailable:"),
        }
    }

    pub fn start_large(self) -> bool {
        self.available >= START
    }
    pub fn start_small(self) -> bool {
        self.available >= SMALL
    }
    pub fn keep(self, samples: usize) -> Duration {
        if !self.start_small() {
            return Duration::ZERO;
        }
        if self.total >= LARGE {
            return Duration::from_secs(600);
        }
        if samples > 10 * 16_000 {
            return Duration::ZERO;
        }
        Duration::from_secs(15)
    }
}

static READING: AtomicBool = AtomicBool::new(false);
static ALLOWED: AtomicBool = AtomicBool::new(false);
static PRESSURE: AtomicBool = AtomicBool::new(false);

pub(super) fn under_pressure() -> bool {
    PRESSURE.load(Ordering::Acquire)
}

fn eligible(s: &SystemSnapshot, desktop: bool) -> bool {
    desktop
        && s.memory_total_bytes >= LARGE
        && s.memory_total_bytes.saturating_sub(s.memory_used_bytes) >= START
        && s.idle_seconds >= 30
        && s.cpu_usage_percent < 25.0
        && s.power_profile
            .as_ref()
            .is_some_and(|p| matches!(p.active.as_str(), "balanced" | "performance"))
}

pub(crate) fn on_snapshot(s: &SystemSnapshot, desktop: bool) {
    let low = s.memory_total_bytes != 0
        && s.memory_total_bytes.saturating_sub(s.memory_used_bytes) < SMALL;
    PRESSURE.store(low, Ordering::Release);
    let allowed = eligible(s, desktop) && super::Ticket::current().valid();
    ALLOWED.store(allowed, Ordering::Release);
    if allowed && !READING.swap(true, Ordering::AcqRel) {
        let ticket = super::Ticket::current();
        let _ = std::thread::Builder::new()
            .name("speech-prefetch".into())
            .spawn(move || {
                let _ = prefetch(|| ALLOWED.load(Ordering::Acquire) && ticket.valid());
            });
    }
}

fn prefetch(allowed: impl Fn() -> bool) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut buf = vec![0; 256 * 1024];
    let mut left = 700 * MIB;
    for name in [
        "encoder.int8.onnx",
        "decoder.int8.onnx",
        "joiner.int8.onnx",
        "tokens.txt",
    ] {
        if !allowed() {
            break;
        }
        let file = std::fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(std::path::Path::new("/opt/yantrik/models/parakeet").join(name))?;
        if !file.metadata()?.is_file() {
            break;
        }
        let mut input: Take<_> = file.take(left);
        while allowed() {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            left -= n as u64;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_long_turn_and_idle_have_separate_limits() {
        let mut room = Room {
            total: 8 * 1024 * MIB,
            available: START,
        };
        assert!(room.start_large());
        assert_eq!(room.keep(160_000), Duration::from_secs(15));
        assert_eq!(room.keep(160_001), Duration::ZERO);
        room.total = LARGE;
        assert_eq!(room.keep(480_000), Duration::from_secs(600));
        room.available = START - 1;
        assert!(!room.start_large() && room.start_small());
        room.available = SMALL - 1;
        assert_eq!(room.keep(1), Duration::ZERO);
        assert!(!Room::default().start_small());
    }

    #[test]
    fn read_ahead_needs_a_quiet_large_desktop_outside_power_saver() {
        let mut s = SystemSnapshot {
            memory_total_bytes: LARGE,
            idle_seconds: 30,
            ..Default::default()
        };
        assert!(!eligible(&s, true));
        s.power_profile = Some(yantrik_os::PowerProfileInfo {
            active: "power-saver".into(),
            offered: vec![],
        });
        assert!(!eligible(&s, true));
        s.power_profile.as_mut().unwrap().active = "balanced".into();
        assert!(eligible(&s, true));
        assert!(!eligible(&s, false));
        s.idle_seconds = 29;
        assert!(!eligible(&s, true));
        s.idle_seconds = 30;
        s.memory_total_bytes = 8 * 1024 * MIB;
        assert!(!eligible(&s, true));
    }
}
