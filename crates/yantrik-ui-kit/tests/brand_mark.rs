//! YBrandMark (#1744) draws at every size in both variants: a known id shows its mark (ink on the
//! plate-less ground), an unknown one the monogram plate. Built through the interpreter in a
//! software window, as `mind_menu_panel.rs` does.

use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType, Rgb565Pixel, TargetPixel};
use slint::platform::WindowAdapter;
use slint::ComponentHandle;
use slint_interpreter::{Compiler, Value};
use std::future::Future;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

struct P(Rc<MinimalSoftwareWindow>);
impl slint::platform::Platform for P {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
        Ok(self.0.clone())
    }
}

#[test]
fn renders_at_every_size_in_both_variants_and_tells_a_mark_from_the_monogram() {
    let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
    slint::platform::set_platform(Box::new(P(window.clone()))).expect("one platform for this test binary");
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // (kind, id, is a mark): the real lookups of yantrik_ui_kit::brand, with one harness "installed".
    let cases = [
        ("provider", "anthropic", true),
        ("provider", "ollama-cloud", true),
        ("provider", "custom", false),
        ("mind", "deepseek", false),
        ("mind", "claude", false),
        ("agent", "claude:c-1", false),
        ("agent", "deepseek:c-1", false),
        ("vendor", "claude", false),
        ("brand", "claude", true),
        ("brand", "not-a-brand", false),
        ("", "anthropic", false),
        ("provider", "", false),
    ];
    for size in [16, 20, 24, 32] {
        for mono in [false, true] {
            for (kind, id, expect_mark) in cases {
                let src = format!(
                    r#"import {{ YBrandMark }} from "y_brand_mark.slint";
export {{ BrandLookup }} from "y_brand_mark.slint";
export component Probe inherits Window {{
    width: 40px; height: 40px;
    background: #101820;
    out property <length> w: m.width;
    out property <bool> is-mark: m.is-mark;
    m := YBrandMark {{ kind: "{kind}"; id: "{id}"; size: {size}px; mono: {mono}; }}
}}"#
                );
                let mut compiler = Compiler::default();
                compiler.set_include_paths(vec![root.join("crates/yantrik-design-tokens/slint"), root.join("crates/yantrik-ui-kit/slint")]);
                let mut fut = Box::pin(compiler.build_from_source(src, root.join("probe.slint")));
                let mut cx = Context::from_waker(Waker::noop());
                let result = loop {
                    if let Poll::Ready(r) = fut.as_mut().poll(&mut cx) {
                        break r;
                    }
                };
                let errs: Vec<String> = result.diagnostics().map(|d| d.to_string()).collect();
                let probe = result.component("Probe").unwrap_or_else(|| panic!("does not compile: {errs:?}")).create().unwrap();
                let installed = |k: &str| k == "deepseek";
                let answer = |f: fn(&str, &dyn Fn(&str) -> bool) -> Option<&'static yantrik_ui_kit::brand::Brand>| {
                    move |a: &[Value]| {
                        let id = match &a[0] {
                            Value::String(s) => s.to_string(),
                            _ => String::new(),
                        };
                        Value::String(yantrik_ui_kit::brand::id_of(f(&id, &installed)).into())
                    }
                };
                probe.set_global_callback("BrandLookup", "mind-of", answer(yantrik_ui_kit::brand::mark_for_harness)).unwrap();
                probe.set_global_callback("BrandLookup", "agent-of", answer(yantrik_ui_kit::brand::mark_for_agent)).unwrap();
                probe
                    .set_global_callback("BrandLookup", "provider-of", |a| match &a[0] {
                        Value::String(s) => Value::String(yantrik_ui_kit::brand::id_of(yantrik_ui_kit::brand::mark_for_provider(s)).into()),
                        _ => Value::String("".into()),
                    })
                    .unwrap();
                probe
                    .set_global_callback("BrandLookup", "vendor-of", |a| match &a[0] {
                        Value::String(s) => Value::String(yantrik_ui_kit::brand::id_of(yantrik_ui_kit::brand::mark_for_vendor(s)).into()),
                        _ => Value::String("".into()),
                    })
                    .unwrap();
                probe.window().set_size(slint::PhysicalSize::new(40, 40));
                probe.show().unwrap();
                slint::platform::update_timers_and_animations();
                let num = |name: &str| match probe.get_property(name).unwrap() {
                    Value::Number(n) => n,
                    o => panic!("{o:?}"),
                };
                assert_eq!(num("w"), size as f64, "{kind}/{id:?} at {size}");
                let is_mark = matches!(probe.get_property("is-mark").unwrap(), Value::Bool(true));
                assert_eq!(is_mark, expect_mark, "{kind}/{id:?}: mark or monogram");
                let mut buf = vec![Rgb565Pixel(0); 40 * 40];
                window.draw_if_needed(|r| {
                    r.render(&mut buf, 40);
                });
                let bg = Rgb565Pixel::from_rgb(0x10, 0x18, 0x20);
                // A mark paints ink on the bare ground; which of the two is drawn is `is-mark`, asserted above.
                if expect_mark {
                    assert!(buf.iter().any(|p| *p != bg), "{kind}/{id:?} at {size}: nothing drawn");
                }
                let _ = probe.hide();
            }
        }
    }
}
