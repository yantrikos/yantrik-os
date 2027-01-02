use super::*;

fn fresh() -> Kept {
    Kept::read(&UserSettings::default(), 95, 100)
}

fn pick(id: &str) -> &'static Theme {
    looks::find(id).unwrap()
}

/// What an older version wrote, as it is loaded now.
fn from(yaml: &str) -> (Kept, UserSettings) {
    let mut s: UserSettings = serde_yaml::from_str(yaml).unwrap();
    bring_over(&mut s);
    if let Some(t) = looks::find(&s.theme) {
        s.theme.clone_from(&t.id);
    }
    (Kept::read(&s, 95, 100), s)
}

#[test]
fn a_look_keeps_the_wallpaper_until_the_person_says_otherwise() {
    let mut k = fresh();
    let mine = k.wallpaper.clone();
    k.choose(pick("ember"), false);
    assert_eq!((k.now.theme.as_str(), k.dark, k.wallpaper.as_str()), ("ember", true, mine.as_str()));
    k.keep_wallpaper = false;
    k.choose(pick("berry"), false);
    assert_eq!(k.wallpaper, pick("berry").wallpaper);
}

#[test]
fn a_look_takes_the_persons_own_colours_off() {
    let mut k = fresh();
    k.choose(pick("dusk"), false);
    assert!(k.set_accent("#7be0b0") && k.set_window("2b2410", false));
    assert_eq!((k.now.accent.as_str(), k.now.window.as_str()), ("#7BE0B0", "#2B2410"));
    k.choose(pick("dusk"), false);
    assert_eq!(k.now, Choice::plain("dusk"));
}

#[test]
fn light_and_dark_bring_back_what_was_on_last_of_each() {
    let mut k = fresh();
    k.choose(pick("forest"), false);
    k.set_accent("#FFD166");
    k.set_mode(Mode::Light, false);
    assert_eq!((k.now.clone(), k.dark), (Choice::plain("sand"), false), "the first light look");
    k.choose(pick("silver"), false);
    k.set_mode(Mode::Dark, false);
    assert_eq!((k.now.theme.as_str(), k.now.accent.as_str()), ("forest", "#FFD166"));
    k.set_mode(Mode::Light, false);
    assert_eq!(k.now.theme, "silver");
}

#[test]
fn automatic_follows_the_day_and_a_choice_against_it_ends_it() {
    let mut k = fresh();
    k.choose(pick("dusk"), true);
    k.set_mode(Mode::Auto, true);
    assert_eq!((k.now.theme.as_str(), k.dark), ("sand", false));
    k.choose(pick("silver"), true);
    assert_eq!(k.mode, Mode::Auto, "a light look by day is no choice against the sun");
    k.turn(true);
    assert_eq!((k.now.theme.as_str(), k.mode), ("dusk", Mode::Auto));
    k.choose(pick("silver"), false);
    assert_eq!(k.mode, Mode::Light);
}

#[test]
fn a_light_window_on_a_dark_look_makes_a_light_desktop_and_keeps_the_accent() {
    let mut k = fresh();
    k.choose(pick("dusk"), false);
    let peach = k.look().accent;
    assert!(k.set_window("#F4ECDF", false));
    assert_eq!((k.now.theme.as_str(), k.now.window.as_str(), k.dark, k.mode), ("sand", "", false, Mode::Light));
    assert_eq!(k.look().accent, peach);
    assert!(k.look().readable(k.look().accent_ink));
    k.set_window("#D8F0E0", false);
    assert_eq!((k.now.theme.as_str(), k.now.window.as_str()), ("sand", "#D8F0E0"));
    k.set_mode(Mode::Dark, false);
    assert_eq!(k.now, Choice::plain("dusk"), "as it was");
    k.set_mode(Mode::Light, false);
    assert_eq!(k.now.window, "#D8F0E0");
}

#[test]
fn a_look_s_own_colour_is_not_one_of_the_persons_own() {
    let mut k = fresh();
    k.choose(pick("dusk"), false);
    k.set_accent("#FF8FB8");
    assert!(k.set_accent("#FFB07C"));
    assert!(k.set_window("#241b48", false));
    assert_eq!(k.now, Choice::plain("dusk"));
    k.set_accent("#FF8FB8");
    assert!(k.set_accent(""));
    assert_eq!(k.now.accent, "", "empty is the look's own");
    for bad in ["red", "#12345", "#GGGGGG", "#1234567"] {
        assert!(!k.set_accent(bad) && !k.set_window(bad, false), "{bad}");
    }
    assert_eq!(k.now, Choice::plain("dusk"));
}

#[test]
fn what_is_written_is_what_is_read() {
    let mut k = fresh();
    k.choose(pick("forest"), false);
    k.set_accent("#FFD166");
    k.set_mode(Mode::Auto, true);
    k.set_window("#D8F0E0", true);
    k.keep_wallpaper = false;
    k.icons = IconStyle::OneTone;
    let mut s = UserSettings::default();
    k.write(&mut s);
    let text = serde_yaml::to_string(&s).unwrap();
    let back: UserSettings = serde_yaml::from_str(&text).unwrap();
    assert_eq!(Kept::read(&back, 95, 100), k);
    // The apps read the same file a line at a time: no second line may look like one of theirs.
    for key in ["theme:", "dark_mode:", "window_color:", "accent_override:", "icon_style:"] {
        assert_eq!(text.lines().filter(|l| l.trim().starts_with(key)).count(), 1, "{key}");
    }
}

#[test]
fn an_older_file_still_loads_as_what_it_was() {
    let (k, s) = from("dark_mode: true\naccent_color: cyan\ntheme: lake\nwallpaper: /home/me/boat.jpg\n");
    assert_eq!((k.now.theme.as_str(), k.dark, k.mode, k.wallpaper.as_str()), ("midnight", true, Mode::Dark, "/home/me/boat.jpg"));
    assert!(k.keep_wallpaper && k.now.accent.is_empty() && s.desk.is_empty());
    // Light was one pale palette under every theme.
    let (k, _) = from("dark_mode: false\ntheme: nightfall\naccent_color: purple\nwallpaper: nightfall\n");
    assert_eq!((k.now.theme.as_str(), k.dark, k.mode), ("silver", false, Mode::Light));
    // Nightfall's own violet is Dusk's own peach now; a violet of the person's own stays violet.
    let (k, _) = from("dark_mode: true\ntheme: nightfall\naccent_color: purple\n");
    assert_eq!((k.now.theme.as_str(), k.now.accent.as_str()), ("dusk", ""));
    let (k, _) = from("dark_mode: true\ntheme: lake\naccent_color: purple\n");
    assert_eq!(k.now.accent, "#A794FF");
    let (k, _) = from("theme: bridge\naccent_color: pink\n");
    assert_eq!((k.now.theme.as_str(), k.now.accent.as_str()), ("graphite", "#FF8FB8"));
    let (_, s) = from("theme: bridge\n");
    assert_eq!(s.desk, "bridge", "its desk stays until a look is chosen");
    // A file of this version is left alone.
    let mut new = UserSettings { look_mode: "dark".into(), accent_color: "pink".into(), ..UserSettings::default() };
    assert!(!bring_over(&mut new) && new.accent_override.is_empty());
}

#[test]
fn a_kept_look_of_the_wrong_kind_or_none_is_the_kinds_first() {
    assert_eq!(Choice::read("", true), Choice::plain("dusk"));
    assert_eq!(Choice::read("sand//", true), Choice::plain("dusk"));
    assert_eq!(Choice::read("nowhere", false), Choice::plain("sand"));
    assert_eq!(Choice::read("silver/#nope/#FFD166", false).accent, "#FFD166");
}
