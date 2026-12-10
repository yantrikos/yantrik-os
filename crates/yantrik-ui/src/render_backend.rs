//! Choosing a Slint renderer that will not cook the CPU.
//!
//! Both renderers are compiled in (see the workspace `slint` features) and Slint picks between
//! them from `SLINT_BACKEND` at startup. Picking wrong is expensive in a way that is not obvious,
//! so the choice is made here rather than left to whoever wrote the launch script.
//!
//! ## Measured, on WSLg with an RTX 3090 Ti reachable
//!
//! Average CPU of the shell over a 20-second window on the animated desktop:
//!
//! | Configuration                              | CPU    |
//! |--------------------------------------------|--------|
//! | `winit-femtovg` + `GALLIUM_DRIVER=d3d12`   |  41 %  |
//! | `winit-software`                           |  98 %  |
//! | `winit-femtovg` with no GPU (llvmpipe)     | 576 %  |
//!
//! The middle row is what the shell shipped with. The top row is the win. The bottom row is the
//! trap, and it is the reason this file exists: femtovg asks OpenGL to do the drawing, and when
//! Mesa answers with llvmpipe, "OpenGL" is a multi-threaded software rasteriser that will happily
//! saturate six cores doing what Slint's own single-threaded rasteriser does in one. Selecting the
//! GPU renderer on a machine that has no usable GPU is therefore not a mild misconfiguration; it
//! is six times *worse* than the thing it replaced.
//!
//! So the rule is: use femtovg only on positive evidence of hardware, and fall back to the
//! software renderer whenever that evidence is missing. An unknown environment gets the safe 98 %,
//! never the 576 %.
//!
//! ## The WSL wrinkle
//!
//! Mesa does not probe `/dev/dxg` on its own — a plain `glxinfo` under WSLg reports llvmpipe and
//! `Accelerated: no` even though the d3d12 driver and the adapter are both right there. The GPU
//! only appears once `GALLIUM_DRIVER=d3d12` is set, so on WSL this function sets it. That is why
//! the check is for the *device node* rather than for anything Mesa reports: by the time Mesa
//! would tell us, we would have had to make the choice already.

use std::path::Path;

/// What we believe about the graphics stack, and why.
struct Verdict {
    backend: &'static str,
    /// Set `GALLIUM_DRIVER` to this before Slint initialises, if it is not already set.
    gallium: Option<&'static str>,
    reason: &'static str,
}

/// Decide the renderer and export the environment Slint reads.
///
/// Must be called before the first Slint call — `App::new()` reads `SLINT_BACKEND` and never looks
/// again. An explicit renderer in `SLINT_BACKEND` always wins. A backend-only `winit` value
/// still needs a renderer decision, so a launch script or a
/// developer debugging a rendering problem can still force either renderer.
pub fn select() -> Renderer {
    let r = select_inner();
    RENDERER_GPU.store(r == Renderer::Gpu, std::sync::atomic::Ordering::SeqCst);
    r
}

fn select_inner() -> Renderer {
    if let Ok(existing) = std::env::var("SLINT_BACKEND") {
        if has_explicit_renderer(&existing) {
            tracing::info!(backend = %existing, "Renderer set explicitly; leaving it alone");
            let r = Renderer::from_backend(&existing);
            let _ = REPORT.set(report_of(r, None, "explicit-slint-backend"));
            return r;
        }
    }

    let v = decide();
    let decision = session_decision();
    let _ = REPORT.set(report_of(
        Renderer::from_backend(v.backend),
        decision.as_ref().and_then(|d| d.driver.as_deref()),
        decision.as_ref().map(|d| d.reason.as_str()).filter(|r| !r.is_empty()).unwrap_or(v.reason),
    ));

    if let Some(driver) = v.gallium {
        // Only fill this in if the operator has not expressed an opinion.
        if std::env::var("GALLIUM_DRIVER").is_err() {
            std::env::set_var("GALLIUM_DRIVER", driver);
            tracing::info!(driver, "Set GALLIUM_DRIVER so Mesa finds the GPU");
        }
    }

    std::env::set_var("SLINT_BACKEND", v.backend);
    tracing::info!(
        backend = v.backend,
        reason = v.reason,
        session_tier = ?decision.as_ref().map(|d| d.tier.as_str()),
        driver = ?decision.as_ref().and_then(|d| d.driver.clone()),
        session_reason = ?decision.as_ref().map(|d| d.reason.clone()),
        "Renderer selected"
    );
    Renderer::from_backend(v.backend)
}

/// Whether the shell is on the GPU tier by the session's answer. Off the GPU tier (CPU, or no session
/// answer: a dev run) a renderer failure is an ordinary failure and the supervisor does nothing special.
fn on_gpu_tier() -> bool {
    session_decision().is_some_and(|d| d.tier == yantrik_render_probe::Tier::Gpu)
}

/// The renderer `select` chose is the GPU one. An explicit software `SLINT_BACKEND` on a `gpu`
/// session makes this false, and then nothing here can end the shell with the renderer-failed code.
static RENDERER_GPU: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The rendering notifier was installed: `set_rendering_notifier` returned `Ok`.
static NOTIFIER_INSTALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set once the rendering notifier has reached its setup state: the GL context exists.
static GL_SET_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// Set when the renderer failed on the GPU tier and the shell must end with the renderer-failed code.
static RENDERER_FAILED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `main` installed the rendering notifier and it returned `Ok` (a backend with none returns an error,
/// which `main` does not report here).
pub fn note_notifier_installed() {
    NOTIFIER_INSTALLED.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// What the shell knows of the attempt it made, for `yantrik_render_probe::may_exit_renderer_failed`.
fn attempt() -> yantrik_render_probe::Attempt {
    use std::sync::atomic::Ordering::SeqCst;
    yantrik_render_probe::Attempt {
        session_gpu: on_gpu_tier(),
        renderer_gpu: RENDERER_GPU.load(SeqCst),
        notifier_installed: NOTIFIER_INSTALLED.load(SeqCst),
        gl_set_up: GL_SET_UP.load(SeqCst),
    }
}

/// The shell could not create its window system or window: on the GPU tier with the GPU renderer
/// chosen, end with the one exit code that says "a GPU attempt was really made and failed"
/// (`yantrik_render_probe::RENDERER_FAILED_EXIT`), which the supervisor (`yantrik-shell`) answers by
/// retrying on the CPU and recording only if that holds. Anywhere else this returns and the caller
/// fails as it did before. Nothing else in the shell uses this code.
pub fn exit_if_gpu_renderer_failed(what: &str, error: &dyn std::fmt::Display) {
    if yantrik_render_probe::may_exit_renderer_failed(yantrik_render_probe::Stage::WindowSystem, attempt()) {
        tracing::error!(%error, "{what}; the GPU attempt failed, ending so the session retries on the CPU");
        std::process::exit(yantrik_render_probe::RENDERER_FAILED_EXIT);
    }
}

/// True once the shell found its renderer failed on the GPU tier (a software GL context, or an event
/// loop that failed before any GL context existed). `main` ends with the renderer-failed exit code
/// after its normal shutdown.
pub fn renderer_failed() -> bool {
    RENDERER_FAILED.load(std::sync::atomic::Ordering::SeqCst)
}

/// The event loop ended in a failure (`Ending::Failure`). Slint's winit backend creates the window and
/// its GL context from inside the loop, so that is where a context that cannot be made is reported
/// (`show()` before the loop only registers the window). A renderer failure only if the GPU renderer
/// was chosen, the notifier was installed and it never saw the GL setup; anything else is a later
/// crash, or a failure of something else, and ends as before (the probe crate's rule).
pub fn note_loop_failure() {
    if yantrik_render_probe::may_exit_renderer_failed(yantrik_render_probe::Stage::LoopFailure, attempt()) {
        tracing::error!("the event loop failed before any GL context was set up on the GPU tier; the GPU attempt failed");
        RENDERER_FAILED.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// `glGetString(GL_RENDERER)` through the `get_proc_address` Slint hands the rendering notifier.
fn gl_renderer_string(get_proc_address: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void) -> Option<String> {
    const GL_RENDERER: u32 = 0x1F01;
    let name = std::ffi::CStr::from_bytes_with_nul(b"glGetString\0").ok()?;
    let f = get_proc_address(name);
    if f.is_null() {
        return None;
    }
    type GlGetString = unsafe extern "system" fn(u32) -> *const std::os::raw::c_char;
    // SAFETY: `glGetString` has this signature in every OpenGL and OpenGL ES; the pointer came from the
    // context's own loader, and the context is current in the rendering notifier's setup state.
    let text = unsafe {
        let get: GlGetString = std::mem::transmute::<*const std::ffi::c_void, GlGetString>(f);
        let p = get(GL_RENDERER);
        if p.is_null() {
            return None;
        }
        std::ffi::CStr::from_ptr(p).to_str().ok()?.to_owned()
    };
    Some(text)
}

/// Called from the rendering notifier's setup state: the GL context turns out to be a software one
/// (`llvmpipe`, `softpipe`, `swrast`: the 576 % CPU case) while the session said GPU. Returns true
/// when the caller must end the event loop; `main` then ends the process with the renderer-failed exit
/// code after its normal shutdown. Always logs the renderer string, which says what the machine got.
pub fn check_gl_context(get_proc_address: &dyn Fn(&std::ffi::CStr) -> *const std::ffi::c_void) -> bool {
    GL_SET_UP.store(true, std::sync::atomic::Ordering::SeqCst);
    let Some(name) = gl_renderer_string(get_proc_address) else {
        tracing::warn!("GL_RENDERER could not be read; the context is not judged");
        return false;
    };
    let software = yantrik_render_probe::is_software_gl(&name);
    tracing::info!(gl_renderer = %name, software, "GL context");
    if software && yantrik_render_probe::may_exit_renderer_failed(yantrik_render_probe::Stage::SoftwareGl, attempt()) {
        RENDERER_FAILED.store(true, std::sync::atomic::Ordering::SeqCst);
        return true;
    }
    false
}

static REPORT: std::sync::OnceLock<serde_json::Value> = std::sync::OnceLock::new();

fn report_of(r: Renderer, driver: Option<&str>, reason: &str) -> serde_json::Value {
    serde_json::json!({
        "tier": if r == Renderer::Gpu { "gpu" } else { "cpu" },
        "driver": driver,
        "reason": reason,
    })
}

/// `describe shell`'s `renderer: { tier, driver, reason }` (#1596): the tier the shell drew with, the
/// kernel driver the probe found (`null` when none), and why — the session's answer when it made one.
pub fn report() -> serde_json::Value {
    REPORT.get().cloned().unwrap_or(serde_json::Value::Null)
}

// `winit` selects a window backend, not a renderer. Leaving it alone lets Slint
// choose OpenGL even on a VM, while our animation policy incorrectly assumes CPU.
fn has_explicit_renderer(backend: &str) -> bool {
    !matches!(backend.trim(), "" | "winit")
}

/// Which drawing path the shell ended up on — the thing callers actually want to branch on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renderer {
    /// Drawing on the GPU. Frames are close to free.
    Gpu,
    /// Drawing on the CPU. Every frame costs real time on the main thread.
    Cpu,
}

impl Renderer {
    fn from_backend(backend: &str) -> Self {
        if backend.contains("femtovg") || backend.contains("skia") {
            Renderer::Gpu
        } else {
            Renderer::Cpu
        }
    }

    /// Milliseconds between ambient animation ticks. `0` disables ambient animation.
    ///
    /// ## Why the CPU answer is "off", not "slower"
    ///
    /// Measured on this shell, fullscreen, software rasteriser: an idle screen with no animation
    /// costs **0.6 %** of a core, and the animated desktop costs **97 %**. Rendering is entirely
    /// on demand — Slint is not burning anything until something asks it to repaint.
    ///
    /// The cost is per frame, and the frame is expensive: one full-screen software repaint of this
    /// desktop takes roughly 96 ms. That number is the whole story. At 60fps the shell was asking
    /// for a frame every 16 ms and finishing one every 96, so it thrashed at ~10fps and a pinned
    /// core. Dropping the request to 100 ms removed the thrash and changed the CPU by almost
    /// nothing, because 10fps of a 96 ms frame is still a saturated core.
    ///
    /// There is no interval that makes an expensive frame cheap. So on the CPU path the ambient
    /// decoration — orb, particles, drifting backdrop — is off by default, and the desktop costs
    /// what an idle screen costs. The features people actually use are the apps and the companion,
    /// not a breathing gradient; spending an entire core on the gradient is what made both feel
    /// slow. On a GPU the same frame is nearly free, so it runs at 60fps there.
    ///
    /// `YANTRIK_AMBIENT_MS` overrides this — set it to tune or to re-enable motion on a CPU box
    /// that has cores to spare.
    pub fn ambient_interval_ms(self) -> i32 {
        if let Ok(raw) = std::env::var("YANTRIK_AMBIENT_MS") {
            match raw.trim().parse::<i32>() {
                Ok(ms) if ms >= 0 => {
                    tracing::info!(ms, "Ambient interval overridden by YANTRIK_AMBIENT_MS");
                    return ms;
                }
                _ => tracing::warn!(
                    value = %raw,
                    "YANTRIK_AMBIENT_MS is not a non-negative integer; ignoring it"
                ),
            }
        }
        match self {
            Renderer::Gpu => 16,
            Renderer::Cpu => 0,
        }
    }
}

/// The decision itself. The session's answer comes first (it ran the probe at start, and its
/// apps inherit it); a shell started some other way asks the same probe itself.
fn decide() -> Verdict {
    if let Some(d) = session_decision() {
        return verdict_for(&d);
    }
    if std::env::var("LIBGL_ALWAYS_SOFTWARE").as_deref() == Ok("1") {
        return Verdict {
            backend: "winit-software",
            gallium: None,
            reason: "software graphics requested; avoid software OpenGL",
        };
    }
    // WSL2: the GPU is behind /dev/dxg, and Mesa reaches it through the d3d12 Gallium driver only
    // when told to. The presence of the node plus the driver is sufficient evidence.
    if Path::new("/dev/dxg").exists() && has_gallium_driver("d3d12") {
        return Verdict {
            backend: "winit-femtovg",
            gallium: Some("d3d12"),
            reason: "WSL /dev/dxg present with the d3d12 Mesa driver",
        };
    }
    // Native Linux: the probe (#1596). A render node is necessary but NOT sufficient — virtio-gpu
    // makes one and then falls back to llvmpipe when the host has nothing to pass through (measured
    // on a Proxmox VM: 272 % CPU). The probe reads the driver, and virtio-gpu only with 3D.
    verdict_for(&yantrik_render_probe::decide_here(yantrik_version::version(), None, None))
}

/// What the session start decided, from `YANTRIK_RENDERER_TIER` and friends, if it did.
pub fn session_decision() -> Option<yantrik_render_probe::Decision> {
    yantrik_render_probe::from_session_env(&|k| std::env::var(k).ok())
}

/// The Slint backend that follows a tier. A GPU verdict still needs a GL path Slint can use, which
/// the probe's tier says exists; a CPU verdict is the software rasteriser.
fn verdict_for(d: &yantrik_render_probe::Decision) -> Verdict {
    use yantrik_render_probe::Tier;
    match d.tier {
        Tier::Gpu => Verdict { backend: "winit-femtovg", gallium: None, reason: "GPU render node (see the renderer tier, #1596)" },
        Tier::Cpu => Verdict {
            backend: "winit-software",
            gallium: None,
            reason: "no GPU found — the software rasteriser is far cheaper than software OpenGL",
        },
    }
}

/// True if Mesa ships the named Gallium driver on this system.
///
/// Without the driver present, exporting `GALLIUM_DRIVER` would send Mesa looking for something
/// that is not there and land us back on llvmpipe — the worst of the three configurations.
fn has_gallium_driver(name: &str) -> bool {
    const DRI_DIRS: &[&str] = &[
        "/usr/lib/x86_64-linux-gnu/dri",
        "/usr/lib/dri",
        "/usr/lib64/dri",
    ];
    let file = format!("{name}_dri.so");
    DRI_DIRS.iter().any(|d| Path::new(d).join(&file).exists())
}

/// True if any DRM render node exists (`/dev/dri/renderD*`).
#[allow(dead_code)]
fn has_render_node() -> bool {
    let Ok(entries) = std::fs::read_dir("/dev/dri") else {
        return false;
    };
    entries.flatten().any(|e| {
        e.file_name()
            .to_str()
            .is_some_and(|n| n.starts_with("renderD"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_only_setting_does_not_bypass_renderer_detection() {
        assert!(!has_explicit_renderer("winit"));
        assert!(!has_explicit_renderer(""));
        assert!(has_explicit_renderer("winit-software"));
        assert!(has_explicit_renderer("winit-femtovg"));
        assert!(has_explicit_renderer("winit-skia"));
        assert!(has_explicit_renderer("qt"));
    }

    #[test]
    fn a_machine_with_no_gpu_gets_the_software_rasteriser() {
        // The decision on this builder reflects whatever hardware it has, but the invariant holds
        // either way: femtovg is never chosen without a positive hardware finding.
        let v = decide();
        if v.backend == "winit-femtovg" {
            assert!(
                Path::new("/dev/dxg").exists() || has_render_node(),
                "femtovg was chosen with no GPU evidence — this is the 576% CPU case"
            );
        } else {
            assert_eq!(v.backend, "winit-software");
        }
        assert!(
            !v.reason.is_empty(),
            "every verdict explains itself in the log"
        );
    }

    #[test]
    fn gallium_is_only_requested_alongside_femtovg() {
        let v = decide();
        if v.gallium.is_some() {
            assert_eq!(
                v.backend, "winit-femtovg",
                "GALLIUM_DRIVER only matters to the GL renderer"
            );
        }
    }

    #[test]
    fn the_cpu_path_disables_ambient_decoration() {
        // Guard against the env override leaking in from the surrounding shell.
        if std::env::var("YANTRIK_AMBIENT_MS").is_ok() {
            return;
        }
        assert_eq!(
            Renderer::Gpu.ambient_interval_ms(),
            16,
            "60fps where frames are free"
        );
        assert_eq!(
            Renderer::Cpu.ambient_interval_ms(),
            0,
            "a 96ms software frame cannot be made cheap by asking for it less often"
        );
    }

    #[test]
    fn only_gl_backends_count_as_gpu() {
        assert_eq!(Renderer::from_backend("winit-femtovg"), Renderer::Gpu);
        assert_eq!(Renderer::from_backend("winit-skia"), Renderer::Gpu);
        assert_eq!(Renderer::from_backend("winit-software"), Renderer::Cpu);
        // Anything unrecognised must be treated as the CPU path: guessing "GPU" for an unknown
        // backend is how a machine ends up drawing decoration at 60fps on a rasteriser.
        assert_eq!(Renderer::from_backend("something-new"), Renderer::Cpu);
    }

    #[test]
    fn a_missing_driver_is_not_reported_as_present() {
        assert!(!has_gallium_driver("definitely-not-a-real-driver"));
    }
}
