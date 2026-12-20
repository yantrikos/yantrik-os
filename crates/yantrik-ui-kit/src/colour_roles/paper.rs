//! The reading page, its controls and the same stock on the desk (#1825).
use super::{contrast, over, pair, read, token};

const THEME: &str = "crates/yantrik-design-tokens/slint/theme.slint";

#[test]
fn paper_follows_the_mode_and_keeps_the_light_palette() {
    let theme = read(THEME);
    for (name, light) in [
        ("paper", "#fbf7e8"),
        ("paper-ink", "#232f2c"),
        ("paper-ink-secondary", "#55605c"),
        ("paper-ink-disputed", "#92421a"),
        ("paper-link", "#1f5f8f"),
        ("paper-role-y", "#8a5a00"),
        ("paper-role-needs-you", "#b3401a"),
        ("paper-role-system", "#1f5f8f"),
        ("paper-keyline", "#2328251f"),
    ] {
        assert!(token(&theme, name).contains("ThemeMode.dark"), "{name}");
        let (dark, day) = pair(&theme, name);
        assert_eq!(day, light, "{name}");
        assert_ne!(dark, day, "{name}");
    }
    let (paper, _) = pair(&theme, "paper");
    let (work, _) = pair(&theme, "bg-deep");
    // A dark page sitting just above the work surface.
    assert!(contrast(&paper, "#ffffff") > 10.0);
    assert!(contrast(&paper, "#000000") > contrast(&work, "#000000"));
}

#[test]
fn paper_text_controls_and_boundaries_read_in_both_modes() {
    let theme = read(THEME);
    for dark in [true, false] {
        let mode = if dark { "dark" } else { "light" };
        let colour = |name: &str| {
            let (night, day) = pair(&theme, name);
            if dark {
                night
            } else {
                day
            }
        };
        let check = |what: &str, ink: &str, ground: &str, min: f64| {
            let ratio = contrast(&over(ink, ground), ground);
            assert!(
                ratio >= min,
                "{what} {ink} on {ground} in {mode} is {ratio:.2}:1"
            );
        };
        let page = colour("paper");
        for name in [
            "paper-ink",
            "paper-ink-secondary",
            "paper-ink-disputed",
            "paper-link",
            "paper-role-y",
            "paper-role-needs-you",
            "paper-role-system",
        ] {
            check(name, &colour(name), &page, 4.5);
        }
        for role in ["role-y", "role-needs-you", "role-system"] {
            assert_eq!(
                colour(&format!("paper-{role}")),
                colour(role),
                "{mode} {role}"
            );
        }
        let code = over(&colour("paper-keyline"), &page);
        check("code", &colour("paper-ink"), &code, 4.5);
        check("rule", &colour("paper-boundary"), &page, 3.0);
        check(
            "quote and empty box",
            &colour("paper-ink-secondary"),
            &page,
            3.0,
        );
        check("Y edge", &colour("paper-role-y"), &page, 3.0);
        check("checked box", &colour("paper-link"), &page, 3.0);
        check("tick", &page, &colour("paper-link"), 3.0);
    }
}
