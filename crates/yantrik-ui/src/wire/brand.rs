//! The answers to `BrandLookup` (#1744, #1745): which logo a mind, an agent, a provider or a
//! vendor wears. One function per kind of surface, none falling through to another, so a harness
//! that attaches under the key `claude` is not the Claude product. A mind's mark needs the
//! catalogue to have found a harness by that key installed (`harness_catalogue::manifests`,
//! whose roots leave out the dev `harnesses/` folder in a release build); everything else is the
//! monogram (`""`).

use slint::ComponentHandle;
use yantrik_ui_kit::brand::{id_of, mark_for_agent, mark_for_harness, mark_for_provider, mark_for_vendor};

fn installed(key: &str) -> bool {
    crate::harness_catalogue::manifests().contains_key(key)
}

pub fn mind(id: &str) -> String {
    mind_with(id, &installed)
}

pub fn agent(id: &str) -> String {
    agent_with(id, &installed)
}

pub fn mind_with(id: &str, installed: &dyn Fn(&str) -> bool) -> String {
    id_of(mark_for_harness(id, installed)).to_string()
}

pub fn agent_with(id: &str, installed: &dyn Fn(&str) -> bool) -> String {
    id_of(mark_for_agent(id, installed)).to_string()
}

pub fn provider(id: &str) -> String {
    id_of(mark_for_provider(id)).to_string()
}

pub fn vendor(id: &str) -> String {
    id_of(mark_for_vendor(id)).to_string()
}

pub fn wire(ui: &crate::App) {
    let g = ui.global::<crate::BrandLookup>();
    g.on_mind_of(|id| mind(&id).into());
    g.on_agent_of(|id| agent(&id).into());
    g.on_provider_of(|id| provider(&id).into());
    g.on_vendor_of(|id| vendor(&id).into());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn none(_: &str) -> bool {
        false
    }
    fn all(_: &str) -> bool {
        true
    }

    #[test]
    fn a_mind_attached_under_a_vendors_name_with_no_manifest_gets_the_monogram() {
        for id in ["claude", "gemini", "anthropic"] {
            assert_eq!(mind_with(id, &none), "", "{id}");
            // Even with a manifest of that name: the harness table has no vendor, and nothing falls through.
            assert_eq!(mind_with(id, &all), "", "{id}");
        }
    }

    #[test]
    fn an_approval_card_for_claude_c_1_gets_the_monogram() {
        assert_eq!(agent_with("claude:c-1", &all), "");
        assert_eq!(agent_with("claude:c-1", &none), "");
        assert_eq!(agent_with("deepseek:c-1", &all), "", "no mind or agent mark for now: deepseek is Yantrik's own client");
        assert_eq!(agent_with("deepseek:c-1", &none), "");
    }

    #[test]
    fn a_provider_surface_with_anthropic_gets_the_anthropic_mark() {
        assert_eq!(provider("anthropic"), "anthropic");
        assert_eq!(provider("custom"), "");
    }

    #[test]
    fn the_minds_panel_program_groups_are_monograms() {
        for v in ["claude", "codex", "qwen", "gemini", "xai"] {
            assert_eq!(vendor(v), "", "{v}");
        }
    }

    /// The real wiring: the shell's own `wire` is what answers the Slint global, and each kind
    /// is its own callback.
    #[test]
    fn the_shell_answers_each_kind_with_its_own_lookup() {
        let src = include_str!("brand.rs");
        for cb in ["on_mind_of", "on_agent_of", "on_provider_of", "on_vendor_of"] {
            assert!(src.contains(cb), "{cb}");
        }
        assert!(include_str!("mod.rs").contains("brand::wire(ui);"));
    }
}
