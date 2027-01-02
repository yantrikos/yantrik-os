use super::*;
use yantrik_app_runtime::theme::looks;

const SHIPPED: [&str; 8] = ["lake", "first-light", "nightfall", "serenity", "aurora", "sunset", "ocean", "nebula"];
/// More than this of any tint is a picture painted over.
const MOST: f32 = 0.35;

fn every_look() -> impl Iterator<Item = (&'static str, Look)> {
    looks::all().iter().map(|t| (t.id.as_str(), Look::resolve(&t.id, t.dark, "", "")))
}

fn read_everywhere(ink: Rgb, tint: Rgb, veil: f32, picture: &Small, places: &[Place]) -> bool {
    let percent = (veil * 100.0).round() as u32;
    picture.squares(places).into_iter().all(|behind| contrast(ink, under(tint, behind, percent)) >= 4.5)
}

/// Every look over every picture that ships, by the picture and never by painting it over.
#[test]
fn bare_words_are_read_over_every_wallpaper_in_every_look_under_a_small_tint() {
    for name in SHIPPED {
        let (pixels, wide, _) = crate::lock_wallpaper::small(name).unwrap();
        let picture = Small { pixels: &pixels, wide };
        for (id, look) in every_look() {
            let desk = words(&look, Some(picture));
            assert!(read_everywhere(desk.ink, desk.tint, desk.veil, &picture, DESK), "{id} over {name}: {desk:?}");
            assert!(desk.veil <= MOST, "{id} over {name}: {desk:?}");
            let along = timeline(&desk, Some(picture));
            assert!(read_everywhere(desk.ink, desk.tint, along, &picture, TIMELINE), "{id} over {name}: the timeline at {along}");
            let locked = lock(&look, Some(picture));
            assert!(read_everywhere(locked.ink, locked.tint, locked.veil, &picture, LOCK), "{id} over {name}: {locked:?}");
            // First light has its sun where the timeline runs and its glow behind the lock's clock and
            // name: neither ink is read there under less. On the home screen that tint is only along
            // the line; on the lock it is what the lock always laid over its picture.
            let most = if name == "first-light" { 0.58 } else { MOST };
            assert!(along <= most && locked.veil <= most, "{id} over {name}: the timeline at {along}, {locked:?}");
        }
    }
}

/// What was wrong on a real machine: nightfall under Silver was grey.
#[test]
fn a_dark_picture_stays_as_it_is_under_a_light_look_and_a_light_one_under_a_dark() {
    let (night, wide, _) = crate::lock_wallpaper::small("nightfall").unwrap();
    let paper = vec![0xee; 48 * 30 * 3];
    for (id, look) in every_look() {
        for (pixels, wide, white) in [(&night, wide, true), (&paper, 48, false)] {
            let picture = Some(Small { pixels, wide });
            let desk = words(&look, picture);
            for words in [desk, lock(&look, picture)] {
                assert_eq!((words.ink == WHITE, words.veil), (white, 0.0), "{id}: {words:?}");
            }
            assert_eq!(timeline(&desk, picture), 0.0, "{id}");
        }
    }
}

#[test]
fn a_picture_nobody_looked_at_is_the_worst_picture() {
    for (id, look) in every_look() {
        for picture in [None, Some(Small { pixels: &[], wide: 0 })] {
            let w = words(&look, picture);
            let worst = if w.ink == WHITE { WHITE } else { [0; 3] };
            assert!(contrast(w.ink, under(w.tint, worst, (w.veil * 100.0).round() as u32)) >= 4.5, "{id}: {w:?}");
        }
    }
}

/// A window colour of somebody's own may be mid-grey, which is no tint for any ink.
#[test]
fn every_window_colour_leaves_both_inks_a_tint() {
    for grey in (0..=255).step_by(5) {
        let hex = format!("#{grey:02X}{grey:02X}{grey:02X}");
        for (ink, tint) in inks(&Look::resolve("dusk", true, &hex, "")) {
            assert!(contrast(ink, tint) >= 12.0, "{hex}: {ink:?} on {tint:?}");
        }
    }
}

#[test]
fn a_plate_follows_the_windows_and_never_lets_its_words_go() {
    for (id, look) in every_look() {
        assert_eq!(plate(&look, 100), 1.0);
        let least = (plate(&look, 1) * 100.0).round() as u32;
        let worst = if look.is_dark() { WHITE } else { [0; 3] };
        for ink in [look.text, look.second_text, look.accent_ink] {
            assert!(contrast(ink, under(look.window, worst, least)) >= 4.5, "{id}");
        }
    }
}
