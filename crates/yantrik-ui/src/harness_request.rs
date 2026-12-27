//! How large a request each harness sends first, and which models cannot take it (#1519).
//!
//! A harness declares `request_tokens` in its manifest (its system prompt plus its tool list).
//! A model whose provider takes fewer tokens per request is *too small* for it: the first
//! request fails with a 413 and the harness resets its session. So such a model is never chosen
//! for the harness by default, the picker marks it, and the harness's card says so before the
//! first message when nothing fits.
//!
//! Pure except [`request_need`], which looks `id` up in the one manifest table
//! (`harness_catalogue::manifests`); it reads no file of its own (#1615).

use yantrik_gateway::Room;

/// The request size `id` declares in its manifest, 0 when it declares none.
pub fn request_need(id: &str) -> u64 {
    need_in(&crate::harness_catalogue::manifests(), id)
}

/// The size by which a pick of the person's is refused for `id` or gives way to another model: [`request_need`], except for the
/// Mind, which keeps the pick whatever its size. The declared size is that of its plain front's first request; people with a
/// Telegram line, a home or servers of their own are on its engine, which counts otherwise (some 7,100 tokens), and whether either
/// fits is the account's to say. Held to a number, calls would go to another account of theirs without a word, from a model at home
/// to a cloud one even (#2040).
/// What the size decides for the Mind: whether the *default* Mind takes over (`default_mind_now::settle`) and the picker's mark.
pub fn held_need(id: &str) -> u64 {
    held_in(&crate::harness_catalogue::manifests(), id)
}

/// [`held_need`] with the manifests as they are on disk now, for a person's action. Not for a timer or the UI thread.
pub fn held_need_fresh(id: &str) -> u64 {
    held_in(&crate::harness_catalogue::manifests_fresh(), id)
}

fn held_in(table: &std::collections::HashMap<String, crate::harness_catalogue::Manifest>, id: &str) -> u64 {
    if keeps_the_pick(id) { 0 } else { need_in(table, id) }
}

/// Whether `id` answers with the person's pick even when its first request may be too large for it.
pub fn keeps_the_pick(id: &str) -> bool {
    id == crate::default_mind::MIND
}

/// `id`'s declared request size in an already-read table: a lookup, no file.
fn need_in(table: &std::collections::HashMap<String, crate::harness_catalogue::Manifest>, id: &str) -> u64 {
    table.get(id).map_or(0, |m| m.request_tokens)
}

/// Whether a model whose room is `room` cannot take a harness's request of `need` tokens.
/// An unknown room is not held against it, and neither is a harness that declares no need.
pub fn too_small(need: u64, room: &Room) -> bool {
    need > 0 && !room.takes(need)
}

/// 12000 as "12,000".
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The picker's words for a model that is too small, naming the harness. A provider's cap that is a
/// per-minute one says so.
pub fn too_small_words(harness: &str, need: u64, room: &Room) -> String {
    let cap = room.per_request().unwrap_or(0);
    let per = if room.per_minute == Some(cap) { "a minute" } else { "at a time" };
    format!("Too small for {harness}: its first request is about {} tokens and this model's provider takes at most {} tokens {per}.", grouped(need), grouped(cap))
}

/// What the person is told when every model they may use is too small for `harness`.
pub fn nothing_fits_words(harness: &str, need: u64) -> String {
    format!("None of your models can take {harness}'s requests (about {} tokens each). Add a larger model or provider, or it will fail on its first message.", grouped(need))
}

/// The first of `models` (in the order given) that takes `need`, `None` when none does.
pub fn first_that_fits<'a>(need: u64, models: &'a [(String, Room)]) -> Option<&'a str> {
    models.iter().find(|(_, room)| !too_small(need, room)).map(|(id, _)| id.as_str())
}

/// What a harness's card says before its first message when no model fits: `None` when one does
/// (or the harness declares no need).
pub fn card_warning(harness: &str, need: u64, models: &[(String, Room)]) -> Option<String> {
    (need > 0 && first_that_fits(need, models).is_none()).then(|| nothing_fits_words(harness, need))
}

/// Every model the person has, with what its provider takes in one request.
fn models_with_room() -> Vec<(String, Room)> {
    let accounts = crate::ai_accounts::accounts();
    crate::ai_accounts::catalogue()
        .models()
        .filter_map(|m| accounts.iter().find(|a| a.id == m.account).map(|a| (m.id.clone(), crate::gateway::accounts::room_for(a, &m.model))))
        .collect()
}

/// A Settings → Minds row, with the warning in its `need` line when the harness declares a request
/// size and no model the person has can take it: said before the first message, not after a 413.
pub fn warned(mut row: crate::harness_catalogue::Row) -> crate::harness_catalogue::Row {
    let need = held_need(&row.id); // the Mind's own reason stands on its row already (`default_mind_settle`)
    if need == 0 {
        return row;
    }
    let models = models_with_room();
    if models.is_empty() {
        return row; // no model at all is a different, louder message
    }
    if let Some(words) = card_warning(&row.name, need, &models) {
        row.need = if row.need.is_empty() { words } else { format!("{} {words}", row.need) };
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    fn room(per_minute: Option<u64>, context: Option<u64>) -> Room {
        Room { per_minute, context, requests_per_minute: None }
    }

    #[test]
    fn request_need_is_a_lookup_in_the_table() {
        use crate::harness_catalogue::Manifest;
        let table = std::collections::HashMap::from([("hermes".to_string(), Manifest { id: "hermes".into(), request_tokens: 12_000, ..Default::default() })]);
        assert_eq!(need_in(&table, "hermes"), 12_000);
        assert_eq!(need_in(&table, "pi"), 0, "no manifest: no declared need");
    }

    #[test]
    fn asking_a_request_need_twice_reads_the_manifests_once() {
        let root = std::env::temp_dir().join(format!("harness-request-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("hermes")).unwrap();
        std::fs::write(root.join("hermes").join(crate::harness_catalogue::MANIFEST), "id: hermes\nrequest_tokens: 12000\n").unwrap();
        let table = crate::harness_catalogue::ManifestTable::new(vec![root]);
        let now = std::time::Instant::now();
        assert_eq!(need_in(&table.fresh(now), "hermes"), 12_000);
        // A person's action asks again (`held_need_fresh` is this): a stat sweep, no parse.
        assert_eq!(need_in(&table.fresh(now), "hermes"), 12_000);
        assert_eq!(table.loads(), 1, "the second ask read no manifest");
    }

    #[test]
    fn a_published_cap_below_the_need_rules_a_model_out() {
        let groq = room(Some(8_000), Some(131_072));
        assert!(too_small(12_000, &groq), "Groq free: 8,000 a request is below Hermes's 12,000");
        assert!(!too_small(6_000, &groq));
        assert!(!too_small(0, &groq), "no declared need: nothing is too small");
    }

    #[test]
    fn an_unknown_room_is_not_held_against_a_model() {
        assert!(!too_small(12_000, &Room::default()), "a private gateway publishes no cap");
        assert!(!too_small(12_000, &room(None, Some(131_072))));
        assert!(too_small(12_000, &room(None, Some(8_192))), "a small context window is a cap too");
    }

    #[test]
    fn the_default_skips_models_that_are_too_small() {
        let models = vec![
            ("free-groq/openai/gpt-oss-20b".to_string(), room(Some(8_000), Some(131_072))),
            ("home/qwen3.8:27b".to_string(), Room::default()),
        ];
        assert_eq!(first_that_fits(12_000, &models), Some("home/qwen3.8:27b"));
        assert_eq!(first_that_fits(0, &models), Some("free-groq/openai/gpt-oss-20b"));
    }

    #[test]
    fn the_card_warns_only_when_nothing_fits() {
        let small = vec![("free-groq/a".to_string(), room(Some(8_000), None))];
        let warned = card_warning("Hermes", 12_000, &small).unwrap();
        assert!(warned.contains("Hermes") && warned.contains("12,000"));
        assert_eq!(card_warning("Hermes", 12_000, &[("x/y".to_string(), Room::default())]), None);
        assert_eq!(card_warning("Hermes", 0, &small), None);
        let said = too_small_words("Hermes", 12_000, &small[0].1);
        assert!(said.starts_with("Too small for Hermes") && said.contains("about 12,000 tokens") && said.contains("at most 8,000 tokens a minute"), "{said}");
        assert!(too_small_words("Hermes", 12_000, &room(None, Some(8_192))).ends_with("8,192 tokens at a time."));
    }

    /// Hermes was answered with a 413 by Groq's free tier on a machine (#1519). So was the Mind, until it sent less (#2058): two of
    /// its steps go into one minute there.
    #[test]
    fn hermes_declares_a_need_above_groqs_free_cap_and_the_mind_half_of_it() {
        let cap = yantrik_ml::provider::pool::tiers::tier("groq").unwrap().tokens_per_minute().unwrap();
        let need = |harness: &str| {
            let text = std::fs::read_to_string(format!("{}/../../harnesses/{harness}/harness.yaml", env!("CARGO_MANIFEST_DIR"))).unwrap();
            serde_yaml::from_str::<crate::harness_catalogue::Manifest>(&text).unwrap().request_tokens
        };
        assert!(need("hermes") > cap, "{}", need("hermes"));
        assert!(need("mind") > 0 && 2 * need("mind") <= cap, "{}", need("mind"));
    }

    /// The Mind's size never takes a pick away: people on its engine work today with an account of 8,000 a minute, or a model at
    /// home with a window of 8,192. Hermes's does, as before.
    #[test]
    fn the_minds_size_never_moves_or_refuses_a_pick() {
        use crate::harness_catalogue::Manifest;
        let table: std::collections::HashMap<_, _> =
            [("mind", 9_000), ("hermes", 12_000)].map(|(id, n)| (id.to_string(), Manifest { id: id.into(), request_tokens: n, ..Default::default() })).into();
        assert_eq!((need_in(&table, "mind"), held_in(&table, "mind")), (9_000, 0), "known, for the default and the picker's mark");
        assert_eq!((need_in(&table, "hermes"), held_in(&table, "hermes")), (12_000, 12_000));
        for room in [room(Some(8_000), Some(131_072)), room(None, Some(8_192))] {
            assert!(!too_small(held_in(&table, "mind"), &room) && too_small(held_in(&table, "hermes"), &room));
        }
        // Everything that refuses a pick or puts another model in its place asks for the held size.
        for (file, src) in [("harness_provider.rs", include_str!("wire/harness_provider.rs")), ("control_harness_model.rs", include_str!("control_harness_model.rs"))] {
            assert!(src.contains("harness_request::held_need_fresh(") && !src.contains("harness_request::request_need"), "{file}");
        }
    }
}
