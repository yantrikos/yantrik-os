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
    assert_eq!(decide(&gpu(), Some(Tier::Cpu), None, "v1").tier, Tier::Cpu);
    let d = decide(&cpu(), Some(Tier::Gpu), None, "v1");
    assert_eq!((d.tier, d.reason.as_str()), (Tier::Gpu, "explicit-gpu"));
    // and over a recorded failure
    let rec = FallbackRecord { os_version: "v1".into(), why: "x".into() };
    assert_eq!(decide(&gpu(), Some(Tier::Gpu), Some(&rec), "v1").tier, Tier::Gpu);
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
    assert_eq!(decide(&gpu(), None, None, "v1").tier, Tier::Gpu);
    assert_eq!(decide(&cpu(), None, None, "v1").tier, Tier::Cpu);
}

#[test]
fn a_recorded_failure_holds_until_the_os_version_changes() {
    let rec = FallbackRecord { os_version: "v1".into(), why: "labwc-gles2-exited".into() };
    let held = decide(&gpu(), None, Some(&rec), "v1");
    assert_eq!((held.tier, held.reason.as_str()), (Tier::Cpu, "fallback-after-gles2-failure"));
    assert_eq!(decide(&gpu(), None, Some(&rec), "v2").tier, Tier::Gpu, "an update tries again");
}

#[test]
fn the_fallback_decision() {
    use AfterExit::*;
    assert_eq!(after_compositor_exit(Tier::Gpu, 0, false), RetryOnCpu);
    assert_eq!(after_compositor_exit(Tier::Gpu, 9, false), RetryOnCpu);
    assert_eq!(after_compositor_exit(Tier::Gpu, 10, false), Leave);
    assert_eq!(after_compositor_exit(Tier::Gpu, 2, true), Leave, "a stop is not a failure");
    assert_eq!(after_compositor_exit(Tier::Cpu, 1, false), Leave, "pixman has nowhere to fall to");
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
    let g = env_lines(&decide(&gpu(), None, None, "v"));
    assert!(g.contains("export WLR_RENDERER=gles2"));
    assert!(g.contains("unset LIBGL_ALWAYS_SOFTWARE") && g.contains("unset WLR_RENDERER_ALLOW_SOFTWARE"));
    assert!(g.contains("YANTRIK_RENDERER_TIER=gpu") && g.contains("YANTRIK_RENDERER_DRIVER=i915"));
    let c = env_lines(&decide(&cpu(), None, None, "v"));
    assert!(c.contains("export WLR_RENDERER=pixman") && c.contains("export LIBGL_ALWAYS_SOFTWARE=1"));
    assert!(c.contains("WLR_RENDERER_ALLOW_SOFTWARE=1") && c.contains("YANTRIK_RENDERER_DRIVER=none"));
}

#[test]
fn the_shell_reads_back_what_the_session_decided() {
    let d = decide(&gpu(), None, None, "v");
    let lines = env_lines(&d);
    let get = |k: &str| {
        lines.lines().find_map(|l| l.strip_prefix(&format!("export {k}="))).map(String::from)
    };
    assert_eq!(from_session_env(&get), Some(d));
    assert_eq!(from_session_env(&|_| None), None);
}
