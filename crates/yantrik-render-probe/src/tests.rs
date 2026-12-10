use super::*;
use std::os::unix::fs::symlink;

struct Tree(PathBuf);
impl Tree {
    fn new(name: &str) -> Tree {
        let p = std::env::temp_dir().join(format!("render-probe-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        Tree(p)
    }
    /// renderD<n> whose device/driver links to a directory called `driver`.
    fn node(&self, n: u32, driver: &str, virtio_features: Option<&str>) {
        let dev = self.0.join(format!("renderD{n}/device"));
        fs::create_dir_all(&dev).unwrap();
        let target = self.0.join(format!("bus-{n}/drivers/{driver}"));
        fs::create_dir_all(&target).unwrap();
        symlink(&target, dev.join("driver")).unwrap();
        if let Some(f) = virtio_features {
            fs::create_dir_all(dev.join("virtio0")).unwrap();
            fs::write(dev.join("virtio0/features"), f).unwrap();
        }
    }
}
impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn each_gpu_driver_is_a_gpu() {
    for d in ["i915", "xe", "amdgpu", "radeon", "nouveau"] {
        let t = Tree::new(d);
        t.node(128, d, None);
        let p = probe(&t.0);
        assert_eq!((p.tier, p.driver.as_deref(), p.reason), (Tier::Gpu, Some(d), "gpu-driver"), "{d}");
    }
}

#[test]
fn virtio_without_3d_is_the_cpu_vm_541() {
    let t = Tree::new("v0");
    t.node(128, "virtio_gpu", Some("0110000000000000"));
    let p = probe(&t.0);
    assert_eq!((p.tier, p.reason), (Tier::Cpu, "virtio-no-3d"));
}

#[test]
fn virtio_with_3d_is_a_gpu() {
    let t = Tree::new("v1");
    t.node(128, "virtio_gpu", Some("1110000000000000"));
    let p = probe(&t.0);
    assert_eq!((p.tier, p.driver.as_deref(), p.reason), (Tier::Gpu, Some("virtio_gpu"), "virtio-3d"));
}

#[test]
fn virtio_with_unreadable_features_is_the_cpu() {
    let t = Tree::new("vx");
    t.node(128, "virtio_gpu", None);
    assert_eq!(probe(&t.0).tier, Tier::Cpu);
}

#[test]
fn no_node_is_the_cpu() {
    let t = Tree::new("none");
    fs::create_dir_all(t.0.join("card0")).unwrap(); // a card is not a render node
    assert_eq!(probe(&t.0).reason, "no-render-node");
    assert_eq!(probe(&t.0.join("missing")).tier, Tier::Cpu);
}

#[test]
fn an_unknown_driver_is_the_cpu() {
    let t = Tree::new("qxl");
    t.node(128, "qxl", None);
    let p = probe(&t.0);
    assert_eq!((p.tier, p.reason), (Tier::Cpu, "unknown-driver"));
}

#[test]
fn two_nodes_one_a_gpu_is_a_gpu_in_either_order() {
    for (cpu_n, gpu_n) in [(128, 129), (129, 128)] {
        let t = Tree::new(&format!("two{cpu_n}"));
        t.node(cpu_n, "ast", None);
        t.node(gpu_n, "amdgpu", None);
        let p = probe(&t.0);
        assert_eq!((p.tier, p.driver.as_deref()), (Tier::Gpu, Some("amdgpu")));
    }
}

#[test]
fn the_uevent_driver_line_is_read_when_there_is_no_link() {
    let t = Tree::new("uevent");
    let dev = t.0.join("renderD128/device");
    fs::create_dir_all(&dev).unwrap();
    fs::write(dev.join("uevent"), "DRIVER=i915\nPCI_ID=8086:46A6\n").unwrap();
    assert_eq!(probe(&t.0).tier, Tier::Gpu);
}

fn gpu() -> Probe {
    Probe { tier: Tier::Gpu, driver: Some("i915".into()), reason: "gpu-driver" }
}
fn cpu() -> Probe {
    Probe { tier: Tier::Cpu, driver: None, reason: "no-render-node" }
}

#[test]
fn the_explicit_key_wins_in_both_directions() {
    assert_eq!(decide(&gpu(), Some(Tier::Cpu), None, "v1", false).tier, Tier::Cpu);
    let d = decide(&cpu(), Some(Tier::Gpu), None, "v1", false);
    assert_eq!((d.tier, d.reason.as_str()), (Tier::Gpu, "explicit-gpu"));
    // and over a recorded failure
    let rec = FallbackRecord { os_version: "v1".into(), why: "x".into() };
    assert_eq!(decide(&gpu(), Some(Tier::Gpu), Some(&rec), "v1", false).tier, Tier::Gpu);
}

#[test]
fn the_key_parses_cpu_and_gpu_only() {
    assert_eq!(parse_explicit(Some(" GPU ")), Some(Tier::Gpu));
    assert_eq!(parse_explicit(Some("cpu")), Some(Tier::Cpu));
    assert_eq!(parse_explicit(Some("auto")), None);
    assert_eq!(parse_explicit(None), None);
}

#[test]
fn no_choice_follows_the_probe() {
    assert_eq!(decide(&gpu(), None, None, "v1", false).tier, Tier::Gpu);
    assert_eq!(decide(&cpu(), None, None, "v1", false).tier, Tier::Cpu);
}

#[test]
fn a_recorded_failure_holds_until_the_os_version_changes() {
    let rec = FallbackRecord { os_version: "v1".into(), why: "labwc-gles2-exited".into() };
    let held = decide(&gpu(), None, Some(&rec), "v1", false);
    assert_eq!((held.tier, held.reason.as_str()), (Tier::Cpu, "fallback-after-gles2-failure"));
    assert_eq!(decide(&gpu(), None, Some(&rec), "v2", false).tier, Tier::Gpu, "an update tries again");
}

#[test]
fn the_compositor_fallback_decision() {
    use AfterExit::*;
    assert_eq!(after_compositor_exit(Tier::Gpu, 0, false, 1), RetryOnCpu);
    assert_eq!(after_compositor_exit(Tier::Gpu, 9, false, 3), RetryOnCpu);
    assert_eq!(after_compositor_exit(Tier::Gpu, 10, false, 3), Leave);
    assert_eq!(after_compositor_exit(Tier::Gpu, 2, true, 3), Leave, "a stop is not a failure");
    assert_eq!(after_compositor_exit(Tier::Gpu, 2, false, 0), Leave, "status 0 within 10 s is a log-out");
    assert_eq!(after_compositor_exit(Tier::Cpu, 1, false, 3), Leave, "pixman has nowhere to fall to");
}

#[test]
fn the_record_round_trips_and_a_link_is_refused() {
    let t = Tree::new("rec");
    let r = FallbackRecord { os_version: "v1-2-gabc".into(), why: "gles2-exited-after-3s".into() };
    let f = t.0.join("rec");
    fs::write(&f, render_record(&r)).unwrap();
    assert_eq!(read_record(&f), Some(r));
    let l = t.0.join("link");
    symlink(&f, &l).unwrap();
    assert_eq!(read_record(&l), None);
    assert_eq!(parse_record("why=x\n"), None);
}

#[test]
fn the_lines_for_each_tier() {
    let g = env_lines(&decide(&gpu(), None, None, "v", false));
    assert!(g.contains("export WLR_RENDERER=gles2"));
    assert!(g.contains("unset LIBGL_ALWAYS_SOFTWARE") && g.contains("unset WLR_RENDERER_ALLOW_SOFTWARE"));
    assert!(g.contains("YANTRIK_RENDERER_TIER=gpu") && g.contains("YANTRIK_RENDERER_DRIVER=i915"));
    let c = env_lines(&decide(&cpu(), None, None, "v", false));
    assert!(c.contains("export WLR_RENDERER=pixman") && c.contains("export LIBGL_ALWAYS_SOFTWARE=1"));
    assert!(c.contains("WLR_RENDERER_ALLOW_SOFTWARE=1") && c.contains("YANTRIK_RENDERER_DRIVER=none"));
}

#[test]
fn the_shell_reads_back_what_the_session_decided() {
    let d = decide(&gpu(), None, None, "v", false);
    let lines = env_lines(&d);
    let get = |k: &str| {
        lines.lines().find_map(|l| l.strip_prefix(&format!("export {k}="))).map(String::from)
    };
    assert_eq!(from_session_env(&get), Some(d));
    assert_eq!(from_session_env(&|_| None), None);
}

#[test]
fn a_compositor_environment_that_sets_a_renderer_forces_the_cpu_tier_whatever_else_says() {
    let rec = None;
    for explicit in [None, Some(Tier::Gpu)] {
        let d = decide(&gpu(), explicit, rec, "v1", true);
        assert_eq!((d.tier, d.reason.as_str()), (Tier::Cpu, "legacy-environment-file"));
        assert_eq!(d.driver.as_deref(), Some("i915"), "the probe's driver is still said");
    }
    let c = env_lines(&decide(&gpu(), None, None, "v1", true));
    assert!(c.contains("WLR_RENDERER=pixman") && c.contains("YANTRIK_RENDERER_TIER=cpu"), "the lines match the tier");
}

#[test]
fn the_legacy_environment_file_is_read_by_key() {
    assert!(legacy_environment("XKB_DEFAULT_LAYOUT=us\nWLR_RENDERER=pixman\n"));
    assert!(legacy_environment("export LIBGL_ALWAYS_SOFTWARE=1\n"));
    assert!(legacy_environment("  WLR_RENDERER = gles2\n"));
    assert!(!legacy_environment("XKB_DEFAULT_LAYOUT=us\nWLR_RENDERER_ALLOW_SOFTWARE=1\nSLINT_BACKEND=winit\n"));
    assert!(!legacy_environment("# WLR_RENDERER=pixman\n"));
    assert!(!legacy_environment(""));
    let t = Tree::new("legacyfile");
    let f = t.0.join("environment");
    assert!(!legacy_environment_file(&f), "a missing file is not legacy");
    fs::write(&f, "WLR_RENDERER=pixman\n").unwrap();
    assert!(legacy_environment_file(&f));
    fs::write(&f, "XKB_DEFAULT_LAYOUT=us\n").unwrap();
    assert!(!legacy_environment_file(&f), "a clean file is not legacy");
    let l = t.0.join("link");
    symlink(&f, &l).unwrap();
    assert!(legacy_environment_file(&l), "a link is not read; the answer errs toward cpu");
}

#[test]
fn only_a_renderer_failure_demotes_the_machine() {
    use AfterShellExit::*;
    assert_eq!(after_shell_exit(Tier::Gpu, RENDERER_FAILED_EXIT), RetryOnCpu);
    // Everything else the shell can end with leaves the tier alone and writes nothing.
    for code in [0, 1, 2, 101, 129, 130, 134, 137, 139, 143, 86, 88, -1] {
        assert_eq!(after_shell_exit(Tier::Gpu, code), Leave, "exit {code}");
    }
    assert_eq!(after_shell_exit(Tier::Cpu, RENDERER_FAILED_EXIT), Leave, "nothing below the CPU tier");
}

#[test]
fn software_gl_is_told_by_the_renderer_string() {
    for s in ["llvmpipe (LLVM 17.0.6, 256 bits)", "softpipe", "SWRAST", "Software Rasterizer", "Mesa llvmpipe"] {
        assert!(is_software_gl(s), "{s}");
    }
    for s in ["Mesa Intel(R) UHD Graphics 630 (CFL GT2)", "AMD Radeon RX 6600 (radeonsi, navi23, LLVM 17.0.6, DRM 3.54)", "NVIDIA GeForce RTX 3090 Ti/PCIe/SSE2", "virgl (Mesa Intel UHD)", ""] {
        assert!(!is_software_gl(s), "{s}");
    }
}

#[test]
fn an_unreadable_os_version_is_unknown_and_matches_itself() {
    assert_eq!(normalise_version(""), "unknown");
    assert_eq!(normalise_version("  \n"), "unknown");
    assert_eq!(normalise_version(" v1 "), "v1");
    let r = FallbackRecord { os_version: String::new(), why: "w".into() };
    let text = render_record(&r);
    assert!(text.starts_with("os=unknown\n"));
    let back = parse_record(&text).unwrap();
    // The same machine, version still unreadable: the record holds.
    let held = decide(&gpu(), None, Some(&back), normalise_version(""), false);
    assert_eq!(held.tier, Tier::Cpu);
    assert_eq!(parse_record("os=\nwhy=x\n").map(|r| r.os_version), Some("unknown".into()), "an old empty record reads as unknown");
}

#[test]
fn the_record_is_written_by_rename_and_never_through_a_link() {
    let t = Tree::new("write");
    let target = t.0.join("elsewhere");
    fs::write(&target, "untouched").unwrap();
    let rec = t.0.join("renderer-fallback");
    symlink(&target, &rec).unwrap();
    let r = FallbackRecord { os_version: "v1".into(), why: "w".into() };
    write_record(&rec, &r).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "untouched", "the link's target is not written");
    assert!(fs::symlink_metadata(&rec).unwrap().is_file(), "the link was replaced by a file");
    assert_eq!(read_record(&rec), Some(r.clone()));
    // A second write replaces the first, and no temporary is left.
    write_record(&rec, &FallbackRecord { why: "w2".into(), ..r }).unwrap();
    assert_eq!(read_record(&rec).unwrap().why, "w2");
    let left: Vec<_> = fs::read_dir(&t.0).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".tmp.")).collect();
    assert!(left.is_empty(), "{left:?}");
}

fn attempt() -> Attempt {
    Attempt { session_gpu: true, renderer_gpu: true, notifier_installed: true, gl_set_up: false }
}

#[test]
fn exit_87_means_a_gpu_attempt_was_really_made_and_failed() {
    use Stage::*;
    // The loop failed before any GL setup, everything in place: yes.
    assert!(may_exit_renderer_failed(LoopFailure, attempt()));
    // ...but after the GL setup it is a later crash.
    assert!(!may_exit_renderer_failed(LoopFailure, Attempt { gl_set_up: true, ..attempt() }));
    // An explicit software SLINT_BACKEND on a gpu session: the chosen renderer is not the GPU one.
    for st in [WindowSystem, LoopFailure, SoftwareGl] {
        assert!(!may_exit_renderer_failed(st, Attempt { renderer_gpu: false, ..attempt() }), "{st:?} with a software backend");
    }
    // A backend with no notifier cannot tell a GL failure from any other.
    assert!(!may_exit_renderer_failed(LoopFailure, Attempt { notifier_installed: false, ..attempt() }));
    assert!(!may_exit_renderer_failed(SoftwareGl, Attempt { notifier_installed: false, ..attempt() }));
    // On the cpu tier, never.
    for st in [WindowSystem, LoopFailure, SoftwareGl] {
        assert!(!may_exit_renderer_failed(st, Attempt { session_gpu: false, ..attempt() }), "{st:?} on cpu");
    }
    // A window system that cannot be created: no notifier can exist yet, so only the tier and the
    // chosen renderer count.
    assert!(may_exit_renderer_failed(WindowSystem, Attempt { notifier_installed: false, ..attempt() }));
    // A software context is told by the notifier, set up or not.
    assert!(may_exit_renderer_failed(SoftwareGl, Attempt { gl_set_up: true, ..attempt() }));
}

#[test]
fn the_record_is_written_only_when_the_cpu_retry_proved_the_cause() {
    assert!(should_record(true, true), "the GPU attempt failed and the CPU retry stayed up: the renderer was the cause");
    assert!(!should_record(true, false), "the CPU retry also died inside the window: not the renderer");
    assert!(!should_record(false, true), "the GPU attempt survived: nothing to record");
    assert!(!should_record(false, false));
}

/// The layout the test VM has (`vga: virtio`, QEMU): the render node's device is the PCI device,
/// driven by `virtio-pci`; the `virtio_gpu` driver and the feature bits belong to the `virtio0` child.
fn virtio_pci_node(t: &Tree, n: u32, bus_driver: &str, child_driver: &str, features: &str) {
    let dev = t.0.join(format!("renderD{n}/device"));
    fs::create_dir_all(dev.join("virtio0")).unwrap();
    let bus = t.0.join(format!("bus-{n}/drivers/{bus_driver}"));
    fs::create_dir_all(&bus).unwrap();
    symlink(&bus, dev.join("driver")).unwrap();
    let vd = t.0.join(format!("virtio-bus-{n}/drivers/{child_driver}"));
    fs::create_dir_all(&vd).unwrap();
    symlink(&vd, dev.join("virtio0/driver")).unwrap();
    fs::write(dev.join("virtio0/features"), features).unwrap();
}

#[test]
fn a_virtio_display_behind_virtio_pci_is_read_through_its_virtio_child() {
    let t = Tree::new("pci-no3d");
    virtio_pci_node(&t, 128, "virtio-pci", "virtio_gpu", "0110000000000000");
    let p = probe(&t.0);
    assert_eq!((p.tier, p.driver.as_deref(), p.reason), (Tier::Cpu, Some("virtio_gpu"), "virtio-no-3d"), "the test VM");
    let t = Tree::new("pci-3d");
    virtio_pci_node(&t, 128, "virtio-pci", "virtio_gpu", "1110000000000000");
    let p = probe(&t.0);
    assert_eq!((p.tier, p.driver.as_deref(), p.reason), (Tier::Gpu, Some("virtio_gpu"), "virtio-3d"));
    // The same shape on a memory-mapped bus (ARM).
    let t = Tree::new("mmio-3d");
    virtio_pci_node(&t, 128, "virtio-mmio", "virtio_gpu", "1");
    assert_eq!(probe(&t.0).reason, "virtio-3d");
    let t = Tree::new("mmio-no3d");
    virtio_pci_node(&t, 128, "virtio-mmio", "virtio-gpu", "0");
    assert_eq!(probe(&t.0).reason, "virtio-no-3d");
}

#[test]
fn a_virtio_bus_with_no_virtio_gpu_under_it_is_unknown_and_cpu() {
    let t = Tree::new("pci-other");
    virtio_pci_node(&t, 128, "virtio-pci", "virtio_net", "1111");
    let p = probe(&t.0);
    assert_eq!((p.tier, p.driver.as_deref(), p.reason), (Tier::Cpu, Some("virtio-pci"), "unknown-driver"), "named so describe says what it was");
    // Unreadable features under a virtio-gpu: no 3D.
    let t = Tree::new("pci-nofeat");
    virtio_pci_node(&t, 128, "virtio-pci", "virtio_gpu", "");
    assert_eq!(probe(&t.0).reason, "virtio-no-3d");
}

#[test]
fn a_device_with_a_driver_we_do_not_know_is_cpu_and_named() {
    // A platform GPU on ARM that is not in the list, a firmware framebuffer, a BMC chip: CPU, named.
    for d in ["panfrost", "simple-framebuffer", "mgag200", "ast"] {
        let t = Tree::new(&format!("unk-{d}"));
        t.node(128, d, None);
        let p = probe(&t.0);
        assert_eq!((p.tier, p.driver.as_deref(), p.reason), (Tier::Cpu, Some(d), "unknown-driver"), "{d}");
    }
}

#[test]
fn a_real_gpu_beside_a_virtio_display_is_a_gpu() {
    let t = Tree::new("both");
    virtio_pci_node(&t, 128, "virtio-pci", "virtio_gpu", "0");
    t.node(129, "amdgpu", None);
    let p = probe(&t.0);
    assert_eq!((p.tier, p.driver.as_deref()), (Tier::Gpu, Some("amdgpu")));
}
