//! Does this machine have a GPU, and which renderers follow from the answer (#1596).
//!
//! One module answers for two callers: the session start (`yantrik-session`, through the
//! `yantrik-render-probe` binary) chooses labwc's renderer from it at every start, and the shell's
//! `render_backend.rs` chooses Slint's. Both used to guess separately, and the installer wrote the
//! CPU answer into /etc/yantrik/session.env for every machine.
//!
//! ## The evidence
//!
//! The kernel driver behind each DRM render node: `/sys/class/drm/renderD*/device/driver` (a link
//! whose last component is the driver's name; `device/uevent`'s `DRIVER=` line is read when the
//! link is not there). A render node alone is NOT evidence: `vga: virtio` with no 3D has
//! `/dev/dri/renderD128` on a host with no GPU, and OpenGL there is llvmpipe, which
//! `render_backend.rs` measured at 576 % CPU.
//!
//! * `i915`, `xe`, `amdgpu`, `radeon`, `nouveau`: a GPU.
//! * `virtio_gpu`: a GPU only when 3D (virgl) is on. Detected from the virtio device's feature
//!   bits, `device/virtio*/features` (a string of `0`/`1`, bit 0 first); bit 0 is
//!   `VIRTIO_GPU_F_VIRGL`. Unreadable, missing or short: CPU.
//! * anything else, or no node: CPU. Two nodes, one a GPU: GPU.
//!
//! Precedence in [`decide`]: an explicit `YANTRIK_RENDERER=cpu|gpu` > the recorded fallback (same
//! OS version only) > the probe. A value that is neither `cpu` nor `gpu` is ignored.

use std::fs;
use std::path::{Path, PathBuf};

/// Where the kernel lists DRM nodes.
pub const DRM_DIR: &str = "/sys/class/drm";

/// How long a GPU-renderer compositor must stay up to count as started (#1596, item 4).
pub const FALLBACK_WINDOW_SECS: u64 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    Gpu,
    Cpu,
}

impl Tier {
    pub fn as_str(self) -> &'static str {
        match self {
            Tier::Gpu => "gpu",
            Tier::Cpu => "cpu",
        }
    }
}

/// What the probe found, before any choice is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub tier: Tier,
    /// The driver the verdict rests on (the GPU's when there is one), if any node had one.
    pub driver: Option<String>,
    /// A slug: `gpu-driver`, `virtio-3d`, `virtio-no-3d`, `unknown-driver`, `no-render-node`.
    pub reason: &'static str,
}

/// A recorded failure of the GPU compositor, valid until the OS version changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FallbackRecord {
    pub os_version: String,
    pub why: String,
}

/// The answer the session and the shell act on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    pub tier: Tier,
    pub driver: Option<String>,
    /// A slug saying who decided: the probe's reasons, `explicit-gpu`, `explicit-cpu`, or
    /// `fallback-after-gles2-failure`.
    pub reason: String,
}

const GPU_DRIVERS: &[&str] = &["i915", "xe", "amdgpu", "radeon", "nouveau"];

fn driver_of(device: &Path) -> Option<String> {
    if let Ok(link) = fs::read_link(device.join("driver")) {
        if let Some(n) = link.file_name() {
            return Some(n.to_string_lossy().into_owned());
        }
    }
    let uevent = fs::read_to_string(device.join("uevent")).ok()?;
    uevent
        .lines()
        .find_map(|l| l.strip_prefix("DRIVER="))
        .map(|d| d.trim().to_string())
}

/// True only when the virtio-gpu behind `device` offers virgl (feature bit 0).
fn virtio_3d(device: &Path) -> bool {
    let Ok(entries) = fs::read_dir(device) else { return false };
    entries.flatten().any(|e| {
        e.file_name().to_string_lossy().starts_with("virtio")
            && fs::read_to_string(e.path().join("features"))
                .map(|f| f.trim().starts_with('1'))
                .unwrap_or(false)
    })
}

/// Probe the render nodes under `drm_dir` (normally [`DRM_DIR`]; a fixture tree in tests).
pub fn probe(drm_dir: &Path) -> Probe {
    let mut nodes: Vec<PathBuf> = fs::read_dir(drm_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .map(|e| e.path())
        .collect();
    nodes.sort();
    let mut best: Option<Probe> = None;
    for node in nodes {
        let device = node.join("device");
        let found = match driver_of(&device) {
            None => Probe { tier: Tier::Cpu, driver: None, reason: "unknown-driver" },
            Some(d) if GPU_DRIVERS.contains(&d.as_str()) => {
                Probe { tier: Tier::Gpu, driver: Some(d), reason: "gpu-driver" }
            }
            Some(d) if d == "virtio_gpu" || d == "virtio-gpu" => {
                if virtio_3d(&device) {
                    Probe { tier: Tier::Gpu, driver: Some(d), reason: "virtio-3d" }
                } else {
                    Probe { tier: Tier::Cpu, driver: Some(d), reason: "virtio-no-3d" }
                }
            }
            Some(d) => Probe { tier: Tier::Cpu, driver: Some(d), reason: "unknown-driver" },
        };
        match &best {
            Some(b) if b.tier == Tier::Gpu => {}
            _ if found.tier == Tier::Gpu => best = Some(found),
            None => best = Some(found),
            _ => {}
        }
    }
    best.unwrap_or(Probe { tier: Tier::Cpu, driver: None, reason: "no-render-node" })
}

/// `YANTRIK_RENDERER`'s value as a tier; anything but `cpu` or `gpu` is no choice.
pub fn parse_explicit(value: Option<&str>) -> Option<Tier> {
    match value?.trim().to_ascii_lowercase().as_str() {
        "cpu" => Some(Tier::Cpu),
        "gpu" => Some(Tier::Gpu),
        _ => None,
    }
}

/// The choice, from the probe, the person's explicit setting and the recorded fallback. Pure.
pub fn decide(
    probe: &Probe,
    explicit: Option<Tier>,
    fallback: Option<&FallbackRecord>,
    os_version: &str,
) -> Decision {
    let d = probe.driver.clone();
    match explicit {
        Some(Tier::Gpu) => return Decision { tier: Tier::Gpu, driver: d, reason: "explicit-gpu".into() },
        Some(Tier::Cpu) => return Decision { tier: Tier::Cpu, driver: d, reason: "explicit-cpu".into() },
        None => {}
    }
    if probe.tier == Tier::Gpu {
        if fallback.is_some_and(|f| f.os_version == os_version) {
            return Decision { tier: Tier::Cpu, driver: d, reason: "fallback-after-gles2-failure".into() };
        }
    }
    Decision { tier: probe.tier, driver: d, reason: probe.reason.into() }
}

/// What the session does when the compositor it started has exited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterExit {
    /// Start it again with pixman, and record why.
    RetryOnCpu,
    /// Not ours to retry: a stop was asked for, it was not the GPU renderer, or it ran long enough.
    Leave,
}

/// The fallback's decision (#1596, item 4). Pure.
pub fn after_compositor_exit(tier: Tier, ran_secs: u64, stopping: bool) -> AfterExit {
    if tier == Tier::Gpu && !stopping && ran_secs < FALLBACK_WINDOW_SECS {
        AfterExit::RetryOnCpu
    } else {
        AfterExit::Leave
    }
}

/// Parse the record file: `os=VERSION` and `why=SLUG` lines.
pub fn parse_record(text: &str) -> Option<FallbackRecord> {
    let get = |k: &str| text.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string());
    let os_version = get("os=").filter(|v| !v.is_empty())?;
    Some(FallbackRecord { os_version, why: get("why=").unwrap_or_default() })
}

pub fn render_record(r: &FallbackRecord) -> String {
    format!("os={}\nwhy={}\n", r.os_version, r.why)
}

/// Read the record, refusing a link: the file is the account's, but nothing is followed.
pub fn read_record(path: &Path) -> Option<FallbackRecord> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 4096 {
        return None;
    }
    parse_record(&fs::read_to_string(path).ok()?)
}

fn plain(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_alphanumeric() || "_.,:+/@-".contains(*c)).collect()
}

/// Shell lines for the session to `eval`: the renderer variables of the decision, and the
/// `YANTRIK_RENDERER_*` the shell reads back (and its apps inherit). Values are plain words.
pub fn env_lines(d: &Decision) -> String {
    let mut out = String::new();
    match d.tier {
        Tier::Gpu => out.push_str(
            "export WLR_RENDERER=gles2\nunset WLR_RENDERER_ALLOW_SOFTWARE\nunset LIBGL_ALWAYS_SOFTWARE\n",
        ),
        Tier::Cpu => out.push_str(
            "export WLR_RENDERER=pixman\nexport WLR_RENDERER_ALLOW_SOFTWARE=1\nexport LIBGL_ALWAYS_SOFTWARE=1\n",
        ),
    }
    out.push_str(&format!("export YANTRIK_RENDERER_TIER={}\n", d.tier.as_str()));
    out.push_str(&format!("export YANTRIK_RENDERER_DRIVER={}\n", plain(d.driver.as_deref().unwrap_or("none"))));
    out.push_str(&format!("export YANTRIK_RENDERER_REASON={}\n", plain(&d.reason)));
    out
}

/// What the session already decided, read back from the environment by the shell; `None` when the
/// shell was not started by a session that ran the probe (a dev run).
pub fn from_session_env(get: &dyn Fn(&str) -> Option<String>) -> Option<Decision> {
    let tier = match get("YANTRIK_RENDERER_TIER")?.as_str() {
        "gpu" => Tier::Gpu,
        "cpu" => Tier::Cpu,
        _ => return None,
    };
    let driver = get("YANTRIK_RENDERER_DRIVER").filter(|d| d != "none" && !d.is_empty());
    Some(Decision { tier, driver, reason: get("YANTRIK_RENDERER_REASON").unwrap_or_default() })
}

/// The decision with the machine's own inputs, for a caller with no session answer to read.
pub fn decide_here(os_version: &str, record_path: Option<&Path>) -> Decision {
    let p = probe(Path::new(DRM_DIR));
    let explicit = parse_explicit(std::env::var("YANTRIK_RENDERER").ok().as_deref());
    let rec = record_path.and_then(read_record);
    decide(&p, explicit, rec.as_ref(), os_version)
}

#[cfg(test)]
mod tests;
