//! The desktop card's buttons are at least 32 px high (epic #1504, item 6). The card draws every
//! button with `size: 1` (YButton's regular size), so this measures a YButton at that size on the
//! Slint testing backend and checks the card's sources use no smaller one.

slint::slint! {
    import { YButton } from "ui/components/y_button.slint";
    export component Probe inherits Window {
        width: 320px;
        height: 120px;
        out property <length> button-height: b.height;
        b := YButton { label: "Show me"; size: 1; }
    }
}

#[test]
fn the_card_button_is_at_least_32px_high() {
    i_slint_backend_testing::init_no_event_loop();
    let probe = Probe::new().unwrap();
    assert!(
        probe.get_button_height() >= 32.0,
        "{}",
        probe.get_button_height()
    );
}

#[test]
fn the_card_surfaces_use_no_compact_buttons() {
    for file in ["desktop_home.slint", "for_you.slint"] {
        let src = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("ui/components")
                .join(file),
        )
        .unwrap();
        assert!(!src.contains("size: 0;"), "{file} draws a 28px button");
    }
}
