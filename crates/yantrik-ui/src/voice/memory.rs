//! The shell owns idle policy. No recognizer or microphone is opened by prefetch.
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use yantrik_os::SystemSnapshot;

const MIB: u64 = 1024 * 1024;
// A nominal 16 GB machine reports less after firmware and kernel reservations.
const LARGE: u64 = 12 * 1024 * MIB;
const START: u64 = 2560 * MIB;
const SMALL: u64 = 1024 * MIB;
const TINY: u64 = 640 * MIB;
// Once weights are resident the remaining budget is for one decode.
const DECODE: u64 = 512 * MIB;

#[derive(Clone, Copy, Default)]
pub(crate) struct Room {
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

    pub fn total(self) -> u64 {
        self.total
    }
    pub fn available(self) -> u64 {
        self.available
    }

    pub fn start_large(self) -> bool {
        self.available >= START
    }
    pub fn start_small(self) -> bool {
        self.available >= SMALL
    }
    pub fn can_load(self, dir: &std::path::Path) -> bool {
        self.start_small() || (self.available >= TINY && installed_tiny(dir))
    }
    pub fn can_decode(self) -> bool {
        self.available >= DECODE
    }
    pub fn keep(self, samples: usize) -> Duration {
        if !self.can_decode() {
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

// Existing images carry tiny in the same directory. Only its known shape
// gets the lower startup limit. Missing or unreadable metadata stays conservative.
fn installed_tiny(dir: &std::path::Path) -> bool {
    use std::os::unix::fs::OpenOptionsExt;
    let Ok(file) = std::fs::File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(dir.join("config.json"))
    else {
        return false;
    };
    if !file
        .metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 65536)
    {
        return false;
    }
    let Ok(cfg) = serde_json::from_reader::<_, serde_json::Value>(file.take(65537)) else {
        return false;
    };
    tiny(&cfg)
}

fn tiny(cfg: &serde_json::Value) -> bool {
    cfg["d_model"] == 384 && cfg["encoder_layers"] == 4 && cfg["decoder_layers"] == 4
}

static OFFSET: AtomicU64 = AtomicU64::new(0);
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
        && s.memory_total_bytes.saturating_sub(s.memory_used_bytes) < DECODE;
    PRESSURE.store(low, Ordering::Release);
    let allowed = eligible(s, desktop) && super::Ticket::current().valid();
    ALLOWED.store(allowed, Ordering::Release);
    if allowed && !READING.swap(true, Ordering::AcqRel) {
        let ticket = super::Ticket::current();
        if std::thread::Builder::new()
            .name("speech-prefetch".into())
            .spawn(move || {
                // Resume only an interrupted read. Missing weights should not cause a polling loop.
                if let Ok(false) = prefetch(|| ALLOWED.load(Ordering::Acquire) && ticket.valid()) {
                    READING.store(false, Ordering::Release);
                }
            })
            .is_err()
        {
            READING.store(false, Ordering::Release);
        }
    }
}

fn prefetch(allowed: impl Fn() -> bool) -> std::io::Result<bool> {
    read_ahead(
        std::path::Path::new("/opt/yantrik/models/parakeet"),
        &OFFSET,
        allowed,
    )
}

fn read_ahead(
    dir: &std::path::Path,
    offset: &AtomicU64,
    allowed: impl Fn() -> bool,
) -> std::io::Result<bool> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut buf = vec![0; 256 * 1024];
    let mut skip = offset.load(Ordering::Acquire);
    let mut left = (700 * MIB).saturating_sub(skip);
    for name in [
        "encoder.int8.onnx",
        "decoder.int8.onnx",
        "joiner.int8.onnx",
        "tokens.txt",
    ] {
        if !allowed() {
            return Ok(false);
        }
        let mut file = std::fs::File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(dir.join(name))?;
        let meta = file.metadata()?;
        if !meta.is_file() {
            return Ok(true);
        }
        if skip >= meta.len() {
            skip -= meta.len();
            continue;
        }
        file.seek(SeekFrom::Start(skip))?;
        skip = 0;
        let mut input = file.take(left);
        loop {
            if !allowed() {
                return Ok(false);
            }
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            left -= n as u64;
            offset.fetch_add(n as u64, Ordering::Release);
        }
    }
    Ok(true)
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
        room.total = 4 * 1024 * MIB;
        room.available = 1200 * MIB;
        assert!(room.start_small());
        room.available -= 290 * MIB;
        assert!(!room.start_small() && room.can_decode());
        assert_eq!(room.keep(16000), Duration::from_secs(15));
        room.available = DECODE - 1;
        assert_eq!(room.keep(1), Duration::ZERO);
        assert!(!Room::default().start_small());
    }

    #[test]
    fn existing_tiny_on_four_gb_and_interrupted_read_ahead() {
        let dir = tempfile::tempdir().unwrap();
        let room = Room {
            total: 4 * 1024 * MIB,
            available: 720 * MIB,
        };
        assert!(!room.can_load(dir.path()));
        let file = dir.path().join("config.json");
        std::fs::write(
            &file,
            r#"{"d_model":384,"encoder_layers":4,"decoder_layers":4}"#,
        )
        .unwrap();
        assert!(room.can_load(dir.path()));
        assert!(Room {
            available: room.available - 150 * MIB,
            ..room
        }
        .can_decode());
        std::fs::write(&file, r#"{"d_model":512}"#).unwrap();
        assert!(!room.can_load(dir.path()));
        for name in [
            "encoder.int8.onnx",
            "decoder.int8.onnx",
            "joiner.int8.onnx",
            "tokens.txt",
        ] {
            std::fs::write(dir.path().join(name), vec![1; 300_000]).unwrap();
        }
        let offset = AtomicU64::new(0);
        assert!(
            !read_ahead(dir.path(), &offset, || offset.load(Ordering::Acquire)
                < 400_000)
            .unwrap()
        );
        assert_eq!(offset.load(Ordering::Acquire), 300_000 + 256 * 1024);
        assert!(read_ahead(dir.path(), &offset, || true).unwrap());
        assert_eq!(offset.load(Ordering::Acquire), 1_200_000);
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
