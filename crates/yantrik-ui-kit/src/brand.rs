//! The registry of third-party marks (#1744): which harness, provider or model family wears which
//! logo. Data only: adding a brand is one `Brand` in `BRANDS` and one row in the table for its kind,
//! plus the SVG under `assets/brands/` and its entry in `brand/third-party/NOTICE.md` (tests hold
//! the three together, and pin each file's SHA-256).
//!
//! A mark is never a claim of identity, so there is one lookup per kind of surface and none falls
//! through to another:
//!
//! * a **mind or agent** surface resolves through `HARNESS_IDS` only, and only for a key that
//!   matches a harness whose `harness.yaml` the catalogue found installed (`installed`): the key a
//!   harness attaches under is chosen by the harness, so it proves nothing by itself;
//! * a **provider** surface uses the catalogue's provider id (`mark_for_provider`);
//! * a **model** shows its family's mark only when its account's provider is that vendor or one
//!   of the fixed `ROUTERS` (`mark_for_model`): any other endpoint can list any model name;
//! * a **vendor** (the Minds panel's program groups) resolves through `VENDOR_IDS`, which is empty
//!   while Claude Code, Codex, Gemini CLI and the rest are pending.
//!
//! Anything unknown, unverified or pending keeps the monogram (`AppInitial`, app_tile.rs).
//! A mark whose licence is unclear is not here at all: it is listed as pending in the NOTICE.

/// One shipped mark.
pub struct Brand {
    /// The brand id the Slint side draws by (`BrandMarks.image`): the Simple Icons slug.
    pub id: &'static str,
    /// The product the mark identifies; also the accessible name.
    pub name: &'static str,
    /// The brand's own colour, `RRGGBB`, from its Simple Icons entry.
    pub hex: &'static str,
    /// Black or near black: the colour variant would vanish on the dark ground, so it tints.
    pub dark_ink: bool,
    /// The trademark owner.
    pub owner: &'static str,
    /// SHA-256 of the SVG as fetched: a test fails when a file is edited.
    pub sha256: &'static str,
}

const fn b(id: &'static str, name: &'static str, hex: &'static str, dark_ink: bool, owner: &'static str, sha256: &'static str) -> Brand {
    Brand { id, name, hex, dark_ink, owner, sha256 }
}

pub const BRANDS: &[Brand] = &[
    b("anthropic", "Anthropic", "191919", true, "Anthropic, PBC", "1cc599f6ebce2016dc388cf84e54a52c6b13487655c7e243554d654c7bce1882"),
    b("claude", "Claude", "D97757", false, "Anthropic, PBC", "2d6fda79eb18ddccca35b799eeb3cece0dfabc22520ce3b10abd25668df9fa93"),
    b("ollama", "Ollama", "000000", true, "Ollama, Inc.", "9c62bf0159ee96c8b58c86a732f33b002b4b3bb165ec86e8ecca51ad6a82dab6"),
    b("googlegemini", "Google Gemini", "8E75B2", false, "Google LLC", "a6228d8846040401e941a39ed17459785e8324dbb7b870ce84233c9b3e9863a0"),
    b("google", "Google", "4285F4", false, "Google LLC", "d8cf9fb2d5e234e03254f1d6400d8cc8160c309b010d031a64f37084b5a21d01"),
    b("mistralai", "Mistral AI", "FA520F", false, "Mistral AI", "88f00cf2e82e4d36bb4fdd0e913df200c6e7d6162ec627cc58cfdd6a4eb17d18"),
    b("huggingface", "Hugging Face", "FFD21E", false, "Hugging Face, Inc.", "aa81744034eecf4ac6b3fb7108dd71223965c7af3c534932391314563b150109"),
    b("perplexity", "Perplexity", "1FB8CD", false, "Perplexity AI, Inc.", "57220c29378ce5e615e7244d2fdfcf5a44fad40dad81a99f2e0e4260c726ca74"),
    b("cloudflare", "Cloudflare", "F38020", false, "Cloudflare, Inc.", "408096d99907fd99e0863cb5d73f77a72537c6a85fd8d5e2704178a83a891f08"),
    b("nvidia", "NVIDIA", "76B900", false, "NVIDIA Corporation", "b0e4cfc12712c840d4d630c9a717200fbd09aeeadbd3faeac13bda2e2ed050b0"),
    b("openrouter", "OpenRouter", "94A3B8", false, "OpenRouter, Inc.", "9148696e3a06d23e8fe2b743ebd3ee1173354dbd7b58d33d1ca6a40ee0018d53"),
    b("vercel", "Vercel", "000000", true, "Vercel, Inc.", "57f1e4135486c566e9878fddd259f7f6bf8ec43f31e7e6e38a36d9e814a1c0e0"),
    b("deepseek", "DeepSeek", "5786FE", false, "Hangzhou DeepSeek Artificial Intelligence Co., Ltd.", "7a55a0a7391d116eba7d32807d6838478f9209f6034612941e74fbb14934e2ef"),
    b("meta", "Meta", "0467DF", false, "Meta Platforms, Inc.", "e3e9db62f59dc477e5917687349b8aa9685b841d40300c1afad60ad85075cd2e"),
    b("lmstudio", "LM Studio", "000000", true, "Element Labs, Inc.", "16e14708a6ecd687e33700b6e9d47e2e60800407d7f995610871603ddbe3816c"),
];

/// Harness keys (`harnesses/<id>/harness.yaml`) → brand. EMPTY on purpose: no mind or agent
/// surface wears a mark for now (#1745, round 3). The `deepseek` harness is Yantrik's own
/// OpenAI-compatible client, not DeepSeek's product, and Pi, Hermes, OpenClaw, Codex and Claude
/// Code have no cleared mark (all pending in the NOTICE).
///
/// An entry may come back only when BOTH hold:
///
/// 1. the attaching process is proven to be that harness: its pid is in the cgroup of the
///    manifest's `unit`, or its uid is that harness's own account. A manifest existing on disk is
///    not enough (the key a harness attaches under is its own choice); and
/// 2. the harness is the vendor's own product, and the vendor's mark is cleared in the NOTICE.
const HARNESS_IDS: &[(&str, &str)] = &[];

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

/// Vendor ids of the Minds panel's program groups (`claude`, `codex`, `qwen`, `gemini`, `xai`).
/// Empty on purpose: those are command-line programs (Claude Code, Codex, Gemini CLI …), not the
/// model vendors, and they are pending in the NOTICE until each has a mark of its own.
const VENDOR_IDS: &[(&str, &str)] = &[];

/// Model families: the start of a model's name → (brand, the provider ids that are that vendor itself).
const MODEL_FAMILIES: &[(&str, &str, &[&str])] = &[
    ("claude", "claude", &["anthropic"]),
    ("gemini", "googlegemini", &["gemini"]),
    ("gemma", "google", &["gemini"]),
    ("llama", "meta", &[]),
    ("mistral", "mistralai", &["mistral"]),
    ("mixtral", "mistralai", &["mistral"]),
    ("deepseek", "deepseek", &["deepseek"]),
];

/// The known routers and local runners whose catalogue of models is other vendors' (OpenRouter,
/// Ollama, LM Studio, Hugging Face, NVIDIA, Cloudflare, Vercel). A model's family mark shows on
/// these and on the vendor's own account; on any other or custom endpoint it does not, because
/// such an endpoint can list a model under any name (#1745, M1).
pub const ROUTERS: &[&str] = &["openrouter", "ollama", "ollama-cloud", "lmstudio", "huggingface", "nvidia-nim", "cloudflare", "vercel"];

fn brand(id: &str) -> Option<&'static Brand> {
    BRANDS.iter().find(|x| x.id == id)
}

fn lookup(table: &[(&str, &'static str)], id: &str) -> Option<&'static Brand> {
    brand(table.iter().find(|(k, _)| *k == id)?.1)
}

/// The mark for a mind, by the key it is attached under, when `installed(key)` says the catalogue
/// found a harness by that key on disk. `None` is the monogram. The announced name is not a
/// parameter: it cannot be used because it cannot be passed.
pub fn mark_for_harness(key: &str, installed: &dyn Fn(&str) -> bool) -> Option<&'static Brand> {
    let key = key.trim();
    if !installed(key) {
        return None;
    }
    lookup(HARNESS_IDS, key)
}

/// An agent id is `<key>:<conversation>`: only the key counts, under the same rule.
pub fn mark_for_agent(agent_id: &str, installed: &dyn Fn(&str) -> bool) -> Option<&'static Brand> {
    mark_for_harness(agent_id.split_once(':').map_or(agent_id, |(k, _)| k), installed)
}

/// A provider by its catalogue id (an account's `provider_type`), never by its name.
pub fn mark_for_provider(provider_type: &str) -> Option<&'static Brand> {
    lookup(PROVIDER_IDS, provider_type.trim())
}

/// A program group of the Minds panel by its vendor id: none are cleared yet.
pub fn mark_for_vendor(vendor_id: &str) -> Option<&'static Brand> {
    lookup(VENDOR_IDS, vendor_id.trim())
}

/// A model (`<account>/<model>`, `<vendor>/<model>` or bare) by its family, shown only when the
/// account's `provider_type` is that vendor itself or one of [`ROUTERS`].
pub fn mark_for_model(model_id: &str, provider_type: &str) -> Option<&'static Brand> {
    let provider = provider_type.trim();
    let name = model_id.rsplit('/').next().unwrap_or(model_id).to_lowercase();
    // A model id is one token: a name with a space in it is a label someone typed, not an id.
    if name.chars().any(|c| !(c.is_ascii_alphanumeric() || "-_.:".contains(c))) {
        return None;
    }
    let (_, brand_id, vendors) = MODEL_FAMILIES.iter().find(|(p, _, _)| {
        name.strip_prefix(p).is_some_and(|rest| rest.chars().next().is_none_or(|c| "-_.:".contains(c) || c.is_ascii_digit()))
    })?;
    (vendors.contains(&provider) || ROUTERS.contains(&provider)).then_some(())?;
    brand(brand_id)
}

/// The brand id for the Slint side, from a lookup's answer: `""` is the monogram.
pub fn id_of(mark: Option<&'static Brand>) -> &'static str {
    mark.map_or("", |b| b.id)
}


#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    fn root() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
    }

    const INSTALLED: &[&str] = &["deepseek", "pi", "hermes", "claude", "gemini"];
    fn on_disk(k: &str) -> bool {
        INSTALLED.contains(&k)
    }
    fn nothing_installed(_: &str) -> bool {
        false
    }

    #[test]
    fn a_mind_resolves_only_through_harness_ids_and_only_when_installed() {
        // No mind wears a mark for now: the table is empty, whatever is installed (#1745, round 3).
        assert!(HARNESS_IDS.is_empty());
        assert_eq!(id_of(mark_for_harness("deepseek", &on_disk)), "", "Yantrik's own client is not DeepSeek's product");
        assert_eq!(id_of(mark_for_harness("deepseek", &nothing_installed)), "");
        // A harness that attaches under a vendor's name, even with a manifest, gets no vendor mark:
        // `claude`, `gemini` and `anthropic` are not in the harness table, and there is no fall-through.
        for key in ["claude", "gemini", "anthropic", "llama", "mistral"] {
            assert!(mark_for_harness(key, &on_disk).is_none(), "{key}");
            assert!(mark_for_harness(key, &nothing_installed).is_none(), "{key}");
        }
        for key in ["pi", "hermes", "openclaw", "", "Claude Code", "../deepseek"] {
            assert!(mark_for_harness(key, &on_disk).is_none(), "{key:?}");
        }
    }

    #[test]
    fn an_agent_id_is_judged_by_its_key_alone() {
        assert!(mark_for_agent("deepseek:c-1", &on_disk).is_none(), "no mind or agent mark for now");
        assert!(mark_for_agent("deepseek:c-1", &nothing_installed).is_none());
        assert!(mark_for_agent("claude:c-1", &on_disk).is_none(), "an approval card for claude:c-1 gets the monogram");
        assert!(mark_for_agent("gemini:main", &on_disk).is_none());
        assert!(mark_for_agent("anthropic:main", &on_disk).is_none());
    }

    #[test]
    fn a_provider_surface_uses_the_provider_table() {
        assert_eq!(id_of(mark_for_provider("anthropic")), "anthropic");
        assert_eq!(id_of(mark_for_provider("ollama-cloud")), "ollama");
        assert_eq!(id_of(mark_for_provider("gemini")), "googlegemini");
        assert_eq!(id_of(mark_for_provider("nvidia-nim")), "nvidia");
        for id in ["", "custom", "claude", "pi", "Anthropic Inc"] {
            assert!(mark_for_provider(id).is_none(), "{id:?}");
        }
    }

    #[test]
    fn a_model_family_shows_only_on_its_vendor_or_a_known_router() {
        assert_eq!(id_of(mark_for_model("anthropic/claude-sonnet-4", "anthropic")), "claude");
        assert_eq!(id_of(mark_for_model("acct/Llama-3.3-70b", "ollama")), "meta");
        assert_eq!(id_of(mark_for_model("x/claude-sonnet-4", "openrouter")), "claude");
        assert_eq!(id_of(mark_for_model("gemma-2", "gemini")), "google");
        // Any other or custom endpoint can list a model under any name.
        assert!(mark_for_model("evil/claude-x", "custom").is_none());
        assert!(mark_for_model("evil/claude-x", "groq").is_none());
        assert!(mark_for_model("evil/claude-x", "").is_none());
        assert!(mark_for_model("evil/gemini-2", "anthropic").is_none(), "a vendor's own account vouches for its own family only");
        assert!(mark_for_model("claude code", "anthropic").is_none(), "a typed label is not a model id");
        assert!(mark_for_model("something-new", "openrouter").is_none());
        for r in ROUTERS {
            assert!(PROVIDER_IDS.iter().any(|(k, _)| k == r), "router {r} is a catalogue provider we know");
        }
    }

    #[test]
    fn the_minds_panel_vendors_are_pending() {
        for v in ["claude", "codex", "qwen", "gemini", "xai", "", "anthropic"] {
            assert!(mark_for_vendor(v).is_none(), "{v:?}");
        }
    }

    #[test]
    fn every_table_row_names_a_shipped_brand_and_file() {
        for (_, brand_id) in HARNESS_IDS.iter().chain(PROVIDER_IDS).chain(VENDOR_IDS) {
            assert!(BRANDS.iter().any(|x| x.id == *brand_id), "{brand_id} is not in BRANDS");
        }
        for (_, brand_id, _) in MODEL_FAMILIES {
            assert!(BRANDS.iter().any(|x| x.id == *brand_id), "{brand_id} is not in BRANDS");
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
        use sha2::{Digest, Sha256};
        for x in BRANDS {
            let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("assets/brands/{}.svg", x.id));
            let bytes = std::fs::read(p).unwrap();
            let sum: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
            assert_eq!(sum, x.sha256, "{}: the file is not the one fetched from Simple Icons", x.id);
            let svg = String::from_utf8(bytes).unwrap();
            for bad in ["<script", "<foreignObject", "href", "<use", "<image", "url(", "<style", "fill="] {
                assert!(!svg.contains(bad), "{}: contains {bad}", x.id);
            }
        }
    }

    fn slint(file: &str) -> String {
        std::fs::read_to_string(root().join("crates").join(file)).unwrap_or_else(|e| panic!("{file}: {e}"))
    }

    /// Every surface that names a harness, provider or model draws its logo with YBrandMark (#1744),
    /// with the kind of lookup its id belongs to and the id expression that is allowed to feed it.
    /// A surface that sheds either fails here.
    #[test]
    fn each_listed_surface_binds_the_right_id_and_kind() {
        // (surface, file under crates/, text that is the binding)
        const SURFACES: &[(&str, &str, &str)] = &[
            ("picker mind chip", "yantrik-ui-kit/slint/model_picker.slint", "brand-kind: \"mind\";"),
            ("picker model chip", "yantrik-ui-kit/slint/model_picker.slint", "brand-id: root.model-brand;"),
            ("picker mind rows", "yantrik-ui-kit/slint/model_picker.slint", "brand-id: m.id;"),
            ("picker model rows", "yantrik-ui-kit/slint/model_picker.slint", "brand-id: m.brand;"),
            ("the bar's working chip (the chip)", "yantrik-ui-kit/slint/y_bar_chip.slint", "kind: \"mind\";\n            id: root.brand-id;"),
            ("the bar's working chip", "yantrik-ui-slint/ui/components/status_bar.slint", "brand-id: WorkingState.mind-id;"),
            ("Minds panel vendors", "yantrik-ui-slint/ui/components/minds_panel.slint", "kind: \"vendor\"; id: g.id;"),
            ("Minds panel choices", "yantrik-ui-slint/ui/components/minds_panel.slint", "kind: \"vendor\"; id: c.vendor;"),
            ("Agents nav", "yantrik-ui-slint/ui/agents_nav.slint", "kind: \"mind\"; id: root.data.id;"),
            ("Agents start", "yantrik-ui-slint/ui/agents_start.slint", "kind: \"mind\"; id: root.mind.id;"),
            ("AI accounts", "yantrik-ui-slint/ui/components/ai_accounts_card.slint", "kind: \"provider\"; id: root.item.provider;"),
            ("add-provider presets", "yantrik-ui-slint/ui/add_provider_panel.slint", "kind: \"provider\"; id: p.id;"),
            ("onboarding presets", "yantrik-ui-slint/ui/onboarding.slint", "kind: \"provider\"; id: prov-item.id;"),
            ("first run minds", "yantrik-ui-slint/ui/onboarding_first_run.slint", "kind: \"mind\"; id: m.id;"),
            ("chat header", "yantrik-ui-slint/ui/components/chat_chrome.slint", "kind: \"mind\";\n                    id: root.mind-id;"),
            ("chat header (bound)", "yantrik-ui-slint/ui/components/intent_lens.slint", "mind-id: PickerState.mind-id;"),
            ("reply header", "yantrik-ui-slint/ui/components/chat_message.slint", "kind: \"mind\";\n                    id: root.mind-id;"),
            ("receipts", "yantrik-ui-kit/slint/y_receipt_row.slint", "kind: \"mind\"; id: root.mind-id;"),
            ("approval card", "yantrik-ui-slint/ui/components/intent_lens.slint", "kind: \"agent\";\n                        id: root.data.agent;"),
        ];
        for (surface, file, binding) in SURFACES {
            let src = slint(file);
            // The status bar binds YBarChip, which draws the mark (checked in its own row).
            if !file.ends_with("status_bar.slint") {
                assert!(src.contains("YBrandMark"), "{surface} ({file}) no longer draws its logo with YBrandMark");
            }
            assert!(src.contains(binding), "{surface} ({file}): the id or kind binding changed: {binding}");
        }
        // The chat composer and Lens selector draw the picker.
        assert!(slint("yantrik-ui-slint/ui/components/chat_composer.slint").contains("BoundPicker"));
        assert!(slint("yantrik-ui-slint/ui/components/picker_state.slint").contains("model-brand: PickerState.model-brand;"));
    }

    /// `kind: "brand"` means "Rust already chose this brand id": it is for the model rows and chips
    /// of the picker only, where the shell has the account's provider and host to judge by. Any
    /// other file using it would let an id pass for a brand unchecked.
    #[test]
    fn kind_brand_appears_only_in_the_model_picker() {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let p = e.path();
                if p.is_dir() {
                    if p.file_name().is_some_and(|n| n == "target" || n == "node_modules") {
                        continue;
                    }
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "slint") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(&root().join("crates"), &mut files);
        walk(&root().join("apps"), &mut files);
        let users: Vec<String> = files
            .iter()
            .filter(|p| std::fs::read_to_string(p).is_ok_and(|s| s.contains("kind: \"brand\"")))
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(users, ["model_picker.slint"], "kind: \"brand\" outside the model picker: {users:?}");
    }

    /// The approval card marks a caller only when it was explicitly confirmed (not merely when the
    /// "not verified" tag happens to be empty), so an unconfirmed caller never looks like one.
    #[test]
    fn the_approval_card_marks_only_an_explicitly_confirmed_caller() {
        let src = slint("yantrik-ui-slint/ui/components/intent_lens.slint");
        assert!(src.contains("root.data.caller-confirmed && root.data.agent != \"\" : YBrandMark"));
        assert!(src.contains("\"\\u{00b7} not verified\"") || src.contains("not verified"), "the unconfirmed wording is kept");
    }

    /// No surface asks for a mark without a kind: YBrandMark draws the monogram for the empty kind.
    #[test]
    fn a_mark_without_a_kind_is_a_monogram() {
        let src = slint("yantrik-ui-kit/slint/y_brand_mark.slint");
        assert!(src.contains("in property <string> kind: \"\";"));
        assert!(!src.contains("brand-of"), "the single catch-all lookup is gone");
    }
}
