//! The registry of third-party marks (#1744): which harness, provider or model family wears which
//! logo. Data only: adding a brand is one `Brand` in `BRANDS` and one row in each `ids` list, plus
//! the SVG under `assets/brands/` and its entry in `brand/third-party/NOTICE.md` (a test holds the
//! three together).
//!
//! The mark is chosen from *our* table, by an id the desktop has verified: a harness's id from its
//! `harness.yaml`, a provider's catalogue id, a model's family. Never from a name or an image the
//! harness announces, so a harness cannot pick its own logo; a logo is a trust signal, like the
//! lookalike names of #1730. Anything unknown, and anything unverified, keeps the monogram
//! (`AppInitial`, app_tile.rs). A mark whose licence is unclear is not here at all: it is listed as
//! pending in the NOTICE and wears the monogram.

/// One shipped mark.
pub struct Brand {
    /// The brand id the Slint side draws by (`BrandMarks.image`): the Simple Icons slug.
    pub id: &'static str,
    /// The product the mark identifies.
    pub name: &'static str,
    /// The brand's own colour, `RRGGBB`, from its Simple Icons entry.
    pub hex: &'static str,
    /// Black or near black: the colour variant would vanish on the dark ground, so it tints.
    pub dark_ink: bool,
    /// The trademark owner.
    pub owner: &'static str,
}

const fn b(id: &'static str, name: &'static str, hex: &'static str, dark_ink: bool, owner: &'static str) -> Brand {
    Brand { id, name, hex, dark_ink, owner }
}

pub const BRANDS: &[Brand] = &[
    b("anthropic", "Anthropic", "191919", true, "Anthropic, PBC"),
    b("claude", "Claude", "D97757", false, "Anthropic, PBC"),
    b("ollama", "Ollama", "000000", true, "Ollama, Inc."),
    b("googlegemini", "Google Gemini", "8E75B2", false, "Google LLC"),
    b("google", "Google", "4285F4", false, "Google LLC"),
    b("mistralai", "Mistral AI", "FA520F", false, "Mistral AI"),
    b("huggingface", "Hugging Face", "FFD21E", false, "Hugging Face, Inc."),
    b("perplexity", "Perplexity", "1FB8CD", false, "Perplexity AI, Inc."),
    b("cloudflare", "Cloudflare", "F38020", false, "Cloudflare, Inc."),
    b("nvidia", "NVIDIA", "76B900", false, "NVIDIA Corporation"),
    b("openrouter", "OpenRouter", "94A3B8", false, "OpenRouter, Inc."),
    b("vercel", "Vercel", "000000", true, "Vercel, Inc."),
    b("deepseek", "DeepSeek", "5786FE", false, "Hangzhou DeepSeek Artificial Intelligence Co., Ltd."),
    b("meta", "Meta", "0467DF", false, "Meta Platforms, Inc."),
    b("lmstudio", "LM Studio", "000000", true, "Element Labs, Inc."),
];

/// Harness ids (`harnesses/<id>/harness.yaml`) → brand. Only harnesses with a cleared mark.
/// Pi, Hermes, OpenClaw, Codex and Claude Code are pending in the NOTICE.
const HARNESS_IDS: &[(&str, &str)] = &[("deepseek", "deepseek")];

/// Provider ids (yantrik-ml's provider catalogue) → brand.
const PROVIDER_IDS: &[(&str, &str)] = &[
    ("anthropic", "anthropic"),
    ("gemini", "googlegemini"),
    ("deepseek", "deepseek"),
    ("mistral", "mistralai"),
    ("nvidia-nim", "nvidia"),
    ("ollama-cloud", "ollama"),
    ("ollama", "ollama"),
    ("lmstudio", "lmstudio"),
    ("huggingface", "huggingface"),
    ("perplexity", "perplexity"),
    ("cloudflare", "cloudflare"),
    ("openrouter", "openrouter"),
    ("vercel", "vercel"),
];

/// Model families: the lower-case start of a model's name → brand.
const MODEL_FAMILIES: &[(&str, &str)] = &[
    ("claude", "claude"),
    ("gemini", "googlegemini"),
    ("gemma", "google"),
    ("llama", "meta"),
    ("mistral", "mistralai"),
    ("mixtral", "mistralai"),
    ("deepseek", "deepseek"),
];

fn lookup(table: &[(&str, &'static str)], id: &str) -> Option<&'static Brand> {
    let brand = table.iter().find(|(k, _)| *k == id)?.1;
    BRANDS.iter().find(|x| x.id == brand)
}

/// The mark for a verified harness id; `None` is the monogram. The harness's announced name
/// is not a parameter: it cannot be used because it cannot be passed.
pub fn mark_for_harness(verified_id: Option<&str>) -> Option<&'static Brand> {
    lookup(HARNESS_IDS, verified_id?)
}

pub fn mark_for_provider(provider_id: &str) -> Option<&'static Brand> {
    lookup(PROVIDER_IDS, provider_id)
}

/// A model by id (`<account>/<model>`, `<vendor>/<model>` or bare), by the family its name starts with.
pub fn mark_for_model(model_id: &str) -> Option<&'static Brand> {
    let name = model_id.rsplit('/').next().unwrap_or(model_id).to_lowercase();
    // A model id is one token: a name with a space in it is a label someone typed, not an id.
    if name.chars().any(|c| !(c.is_ascii_alphanumeric() || "-_.:".contains(c))) {
        return None;
    }
    let family = MODEL_FAMILIES.iter().find(|(p, _)| {
        name.strip_prefix(p).is_some_and(|rest| rest.chars().next().is_none_or(|c| "-_.:".contains(c) || c.is_ascii_digit()))
    })?;
    BRANDS.iter().find(|x| x.id == family.1)
}

/// `brand::mark_for(id)`: the one entry the shell answers `BrandLookup.brand-of` with. `id` is a
/// harness id, a provider id or a model id the desktop already holds; harness ids win, then
/// providers, then model families. The brand id, or `""` for the monogram.
pub fn mark_for(id: &str) -> &'static str {
    let id = id.trim().to_lowercase();
    // An agent id is `<harness>:<conversation>` (`pi:c-7f3a91`): the harness part names the brand.
    if let Some((harness, _)) = id.split_once(':') {
        if let Some(b) = mark_for_harness(Some(harness)) {
            return b.id;
        }
    }
    mark_for_harness(Some(&id))
        .or_else(|| mark_for_provider(&id))
        .or_else(|| mark_for_model(&id))
        .map_or("", |b| b.id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    #[test]
    fn known_ids_resolve() {
        assert_eq!(mark_for("anthropic"), "anthropic");
        assert_eq!(mark_for("ollama-cloud"), "ollama");
        assert_eq!(mark_for("gemini"), "googlegemini");
        assert_eq!(mark_for("deepseek"), "deepseek");
        assert_eq!(mark_for("nvidia-nim"), "nvidia");
        assert_eq!(mark_for("ollama/claude-sonnet-4"), "claude");
        assert_eq!(mark_for("acct/Llama-3.3-70b"), "meta");
        assert_eq!(mark_for("deepseek:c-7f3a91"), "deepseek", "an agent id names its harness");
        assert_eq!(mark_for("Anthropic"), "anthropic", "ids are matched without case");
    }

    #[test]
    fn unknown_ids_give_the_monogram() {
        for id in ["", "pi", "hermes", "openclaw", "something-new", "claude code", "../anthropic"] {
            assert_eq!(mark_for(id), "", "{id:?}");
        }
    }

    #[test]
    fn a_harness_announcing_a_name_without_a_verified_id_gets_the_monogram() {
        // The announced name never reaches the lookup; an unverified harness has no id to give.
        assert!(mark_for_harness(None).is_none());
        // And an announced name is not an id, even when it names a brand.
        assert!(mark_for_harness(Some("Claude Code")).is_none());
        assert!(mark_for_harness(Some("claude-code")).is_none(), "pending: no cleared mark");
        assert!(mark_for_harness(Some("anthropic")).is_none(), "a provider id is not a harness id");
    }

    #[test]
    fn every_table_row_names_a_shipped_brand_and_file() {
        for (_, brand) in HARNESS_IDS.iter().chain(PROVIDER_IDS).chain(MODEL_FAMILIES) {
            assert!(BRANDS.iter().any(|x| x.id == *brand), "{brand} is not in BRANDS");
        }
        for x in BRANDS {
            let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/brands/{}.svg", x.id));
            assert!(p.is_file(), "{} has no asset", x.id);
            assert_eq!(x.hex.len(), 6);
        }
    }

    #[test]
    fn every_shipped_asset_has_a_notice_entry_with_a_licence() {
        let notice = std::fs::read_to_string(root().join("brand/third-party/NOTICE.md")).expect("NOTICE.md");
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/brands");
        let mut files = 0;
        for e in std::fs::read_dir(dir).unwrap() {
            let name = e.unwrap().file_name().into_string().unwrap();
            let Some(id) = name.strip_suffix(".svg") else { panic!("{name}: only .svg here") };
            files += 1;
            assert!(BRANDS.iter().any(|x| x.id == id), "{id}.svg is not in the registry");
            let row = notice
                .lines()
                .find(|l| l.starts_with('|') && l.contains(&format!("`{id}.svg`")))
                .unwrap_or_else(|| panic!("{id}.svg has no NOTICE row"));
            let cells: Vec<&str> = row.split('|').map(str::trim).collect();
            // | file | product | source URL | licence | fetched | trademark owner |
            assert!(cells[3].starts_with("https://"), "{id}: source URL");
            assert!(cells[4].contains("CC0-1.0"), "{id}: licence");
            assert!(cells[5].len() == 10, "{id}: date fetched");
            let owner = BRANDS.iter().find(|x| x.id == id).unwrap().owner;
            assert_eq!(cells[6], owner, "{id}: trademark owner");
        }
        assert_eq!(files, BRANDS.len());
    }

    #[test]
    fn marks_are_shipped_unaltered() {
        // As fetched from Simple Icons: one path, no fill of ours, no cropping of the viewBox.
        for x in BRANDS {
            let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/brands/{}.svg", x.id));
            let svg = std::fs::read_to_string(p).unwrap();
            assert!(svg.contains("viewBox=\"0 0 24 24\""), "{}", x.id);
            assert!(!svg.contains("fill="), "{}: recoloured in the file", x.id);
        }
    }

    /// Every surface that names a harness, provider or model draws its logo with YBrandMark (#1744),
    /// directly or through a kit component that does. A surface that sheds it fails here.
    #[test]
    fn each_listed_surface_uses_ybrandmark() {
        // (surface, file under crates/, a text only the mark's use writes)
        const SURFACES: &[(&str, &str, &str)] = &[
            ("model picker: mind chip, model chip, mind and model rows", "yantrik-ui-kit/slint/model_picker.slint", "YBrandMark"),
            ("the bar's working state", "yantrik-ui-kit/slint/y_bar_chip.slint", "YBrandMark"),
            ("the bar's working state (status bar binds it)", "yantrik-ui-slint/ui/components/status_bar.slint", "brand-id: WorkingState.mind-id"),
            ("Minds panel and its add choices", "yantrik-ui-slint/ui/components/minds_panel.slint", "YBrandMark"),
            ("minds list in Agents (nav)", "yantrik-ui-slint/ui/agents_nav.slint", "YBrandMark"),
            ("minds in Agents (start)", "yantrik-ui-slint/ui/agents_start.slint", "YBrandMark"),
            ("AI accounts", "yantrik-ui-slint/ui/components/ai_accounts_card.slint", "YBrandMark"),
            ("add-provider panel presets", "yantrik-ui-slint/ui/add_provider_panel.slint", "YBrandMark"),
            ("onboarding provider presets", "yantrik-ui-slint/ui/onboarding.slint", "YBrandMark"),
            ("first run minds", "yantrik-ui-slint/ui/onboarding_first_run.slint", "YBrandMark"),
            ("chat composer and Lens model selector (the picker)", "yantrik-ui-slint/ui/components/chat_composer.slint", "BoundPicker"),
            ("chat messages and the reply header", "yantrik-ui-slint/ui/components/chat_message.slint", "YBrandMark"),
            ("chat header", "yantrik-ui-slint/ui/components/chat_chrome.slint", "YBrandMark"),
            ("day ledger", "yantrik-ui-slint/ui/components/day_ledger.slint", "YBrandMark"),
            ("receipts", "yantrik-ui-kit/slint/y_receipt_row.slint", "YBrandMark"),
            ("approval card's verified-caller line", "yantrik-ui-slint/ui/components/intent_lens.slint", "YBrandMark"),
        ];
        for (surface, file, needle) in SURFACES {
            let src = std::fs::read_to_string(root().join("crates").join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
            assert!(src.contains(needle), "{surface} ({file}) no longer draws its logo with YBrandMark");
        }
    }

    /// The verified-caller line shows a mark only for a caller the machine confirmed.
    #[test]
    fn the_approval_card_marks_only_a_confirmed_caller() {
        let src = std::fs::read_to_string(root().join("crates/yantrik-ui-slint/ui/components/intent_lens.slint")).unwrap();
        assert!(src.contains("root.data.agent != \"\" && root.data.identity-tag == \"\" : YBrandMark"));
    }
}
