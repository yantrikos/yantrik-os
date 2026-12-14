//! The Slint arithmetic against its pure Rust twins.
//!
//! `header_layout` and `scaffold_layout` are the specification of record; the components draw
//! with the same numbers. These tests run the real `.slint` through the interpreter (no window,
//! the software renderer's minimal platform) and require the same answers at the spec's widths
//! and at every breakpoint. One test function, because Slint is thread-bound and the platform is
//! installed once.
use crate::scaffold_layout::{plan, sidebar_width, INSPECTOR};
use slint_interpreter::{Compiler, ComponentInstance, Value};
use std::future::Future;
use std::path::PathBuf;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

struct Platform;
impl slint::platform::Platform for Platform {
    fn create_window_adapter(&self) -> Result<Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
        use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
        Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
    }
}

pub fn compile(src: &str) -> slint_interpreter::CompilationResult {
    let root = repo();
    let mut compiler = Compiler::default();
    compiler.set_include_paths(vec![
        root.join("crates/yantrik-design-tokens/slint"),
        root.join("crates/yantrik-ui-kit/slint"),
    ]);
    let mut fut = Box::pin(compiler.build_from_source(src.to_string(), root.join("crates/yantrik-ui-kit/slint/probe.slint")));
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(r) = fut.as_mut().poll(&mut cx) {
            return r;
        }
    }
}

fn instance(src: &str, name: &str) -> ComponentInstance {
    let result = compile(src);
    let errors: Vec<String> = result
        .diagnostics()
        .filter(|d| d.level() == slint_interpreter::DiagnosticLevel::Error)
        .map(|d| d.to_string())
        .collect();
    assert!(errors.is_empty(), "does not compile:\n  {}", errors.join("\n  "));
    result.component(name).unwrap().create().unwrap()
}

fn num(i: &ComponentInstance, name: &str) -> f64 {
    match i.get_property(name).unwrap() {
        Value::Number(n) => n,
        other => panic!("{name} is {other:?}"),
    }
}
fn flag(i: &ComponentInstance, name: &str) -> bool {
    match i.get_property(name).unwrap() {
        Value::Bool(b) => b,
        other => panic!("{name} is {other:?}"),
    }
}

#[test]
fn the_slint_arithmetic_matches_the_rust_twins() {
    slint::platform::set_platform(Box::new(Platform)).ok();
    scaffold();
}

fn scaffold() {
    let t = instance(
        r#"import { AppScaffold } from "app_scaffold.slint";
export component Probe inherits Window {
    in property <length> w: 1000px;
    in property <bool> sw: true;
    in property <bool> sel: false;
    width: root.w; height: 600px;
    f := AppScaffold { width: root.w; height: 600px; sidebar-wanted: root.sw; has-selection: root.sel; selection-key: "k"; }
    out property <length> sidebar: f.sidebar-width;
    out property <length> inspector: f.inspector-width;
    out property <length> work-x: f.work-x;
    out property <length> work-width: f.work-width;
    out property <bool> persistent: f.sidebar-persistent;
    out property <bool> shown: f.inspector-shown;
    out property <int> bar: f.inspector-bar-height / 1px;
}"#,
        "Probe",
    );
    for sw in [true, false] {
        for sel in [true, false] {
            t.set_property("sw", Value::Bool(sw)).unwrap();
            t.set_property("sel", Value::Bool(sel)).unwrap();
            for l in 380..=2100 {
                t.set_property("w", Value::Number(l as f64)).unwrap();
                let want = plan(l as f32, sw, sel);
                let got = (flag(&t, "persistent"), flag(&t, "shown"));
                assert_eq!(got, (want.sidebar, want.inspector), "width {l}, sidebar wanted {sw}, selection {sel}");
                let s = if want.sidebar { sidebar_width(l as f32) } else { 0.0 };
                assert_eq!(num(&t, "sidebar") as f32, s, "sidebar at {l}");
                assert_eq!(num(&t, "inspector") as f32, if want.inspector { INSPECTOR } else { 0.0 }, "inspector at {l}");
                if want.sidebar || want.inspector {
                    let work = l as f32 - s - if want.inspector { INSPECTOR } else { 0.0 } - if want.sidebar { 1.0 } else { 0.0 } - if want.inspector { 1.0 } else { 0.0 };
                    assert_eq!(num(&t, "work-width") as f32, work, "work at {l}");
                }
            }
        }
    }
    assert_eq!(num(&t, "bar"), 54.0);
}
