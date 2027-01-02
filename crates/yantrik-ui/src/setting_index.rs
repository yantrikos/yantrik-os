//! Static names only. No account, provider, machine or preference values.
#[derive(Debug, PartialEq, Eq)]
pub struct Place {
    #[cfg(test)]
    pub actions: &'static str,
    pub id: &'static str,
    pub target: i32,
    pub page: i32,
    pub name: &'static str,
    pub words: &'static [&'static str],
    pub instruction: &'static str,
}

macro_rules! index {
    ($($page:literal => $title:literal { $(
        $target:literal $id:literal $name:literal [$($word:literal),+] $help:literal $actions:literal;
    )+ })+) => {
        pub const PAGES: [&str; 10] = [$($title),+];
        pub static PLACES: &[Place] = &[$($(Place {
            #[cfg(test)] actions: $actions,
            id: $id, target: $target, page: $page, name: $name,
            words: &[$($word),+],
            instruction: concat!("In Settings, under ", $title, ", ", $help),
        },)+)+];
    };
}

// An entry makes a control searchable. Only the explicit geometry allowlist
// in setting_places can make it pointable. Keep repeated rows as families.
index! {
    0 => "Appearance" {
        1 "shell.set_wallpaper" "Wallpaper" ["wallpaper","desktop wallpaper","background","desktop background","wallpaper picker","background picture","desktop picture","wallpaper picture"] "pick a wallpaper or use Custom for your own picture." "wallpaper-changed";
        2 "shell.set_dark_style.dark" "Dark" ["dark","dark mode","dark appearance","dark theme"] "choose Dark to switch to dark mode." "set-mode";
        3 "shell.set_dark_style.light" "Light" ["light","light mode","light appearance","light theme"] "choose Light to switch to light mode." "";
        4 "appearance.text" "Text size" ["text size","font size","bigger text","larger text","bigger fonts","text bigger","font bigger","fonts bigger","type bigger","larger fonts","text smaller","text scale"] "choose a percentage by Text size." "set-text-size";
        5 "appearance.accent" "Accent" ["accent color","accent colour","accent","highlight color","accent colors","accent colours"] "choose a dot by Accent, or the pencil for a colour of your own." "set-accent pick-accent pick-accent-hue";
        6 "appearance.theme" "Look" ["theme","themes","looks","desktop theme","color scheme","colour scheme"] "choose one of the eight looks at the top." "choose-look match-wallpaper take-back";
        102 "appearance.window" "Window colour" ["window colour","window color","window colours","window tint","colour of windows","color of windows"] "choose a dot by Window colour." "set-window pick-window pick-window-hue";
        103 "appearance.see-through" "See-through" ["see-through","see through","transparency","transparent windows","window transparency","window opacity"] "move the slider by See-through." "set-see-through";
        104 "appearance.icons" "Icons" ["icon style","icon colours","icon colors","app icons","coloured icons"] "choose Colour, One tone or Accent by Icons." "set-icons";
        105 "appearance.keep" "Keep my wallpaper" ["keep my wallpaper","keep wallpaper"] "use the switch Keep my wallpaper." "set-keep-wallpaper";
        7 "appearance.resolution" "Resolution" ["resolution","screen resolution","display resolution"] "read the current resolution below Wallpaper." "";
    }
    1 => "AI & Intelligence" {
        10 "ai.provider" "Add Provider" ["provider","providers","ai provider","ai providers","add provider","add a provider","add an ai provider","api key","api endpoint","local model","ollama","provider endpoint"] "use Add Provider in Providers." "add-provider connect-provider provider-model-search provider-preset-selected provider-url-changed save-provider";
        11 "ai.models" "Refresh models" ["models","model list","refresh models","refresh the models","available models","list of models"] "use the refresh button beside Models." "refresh-models select-model";
        12 "ai.user" "User" ["user name","username","my name","name","display name","what you call me"] "edit User in Companion." "rename-user";
        13 "ai.companion" "Companion name" ["companion name","companion's name","assistant name","your name"] "edit Companion in the Companion section." "rename-companion";
        14 "ai.history" "Interaction history" ["interaction history","conversation history","chat history","history"] "open Interaction history." "navigate-to(4)";
        15 "ai.personality" "Personality" ["personality","assistant personality","companion personality","your personality"] "open Personality." "navigate-to(5)";
        16 "ai.memory" "Memory Browser" ["memory browser","memories","saved memories","memory","memory retention","what you remember","browsing memory"] "open Memory Browser." "navigate-to(6)";
        17 "ai.accounts" "AI accounts" ["ai accounts","ai account","automatic switching","auto switch","sharing settings","privacy and sharing","cloud accounts","account limits","usage","budget","usage limits","routing","sharing","share data","private lane","data sharing","model sharing"] "review AI accounts and the sharing choices there." "set-auto-switch set-sharing passes-on start-again use-as-lane refresh";
        18 "ai.free" "Free AI accounts" ["free ai","free ai accounts","free accounts","free tier"] "look under Free AI accounts." "cancel-remove confirm-remove have-key open-keys paste remove replace set-expanded skip start toggle unskip";
        19 "ai.setup" "Built-in companion" ["built-in companion","built in companion","companion model","companion setup","use this computer's setup"] "review the model and setup for Built-in companion." "";
        20 "ai.tools" "Tool permission" ["tool permission","tool permissions","companion tools"] "review Tool permission in Built-in companion." "cycle-tool-permission";
        21 "ai.mode" "What it may do without asking" ["ask mode","auto mode","plan mode","bypass mode","mode","mind mode","permission mode","what it may do without asking"] "review What it may do without asking." "mind-bypass-requested mind-mode-chosen";
        22 "ai.decision" "Decision model" ["decision model","decision making","decision preset"] "review Decision model." "decision-choose decision-save decision-test decision-toggle-use choose save test toggle-use";
        23 "ai.vault" "Credential vault" ["credential vault","credentials","vault","key storage","vault passphrase","set a passphrase"] "read Credential vault in Privacy." "vault-set-passphrase";
        24 "ai.runs" "What runs on what" ["what runs on what","model assignments","which model is running"] "look under What runs on what." "";
        25 "ai.manage" "Manage providers" ["manage providers","remove provider","remove a provider","test provider","test a provider","provider models","edit provider","primary provider"] "open the provider row under Providers for its models, tests and companion options." "delete-provider edit-provider set-primary-provider test-provider";
    }
    2 => "Desktop" {
        30 "desktop.workspace" "Your workspace" ["workspace","workspaces","overview","desktop overview","everyday","workspace mode","desktop mode","agent mode","desktop windows"] "choose Everyday or Overview in Your workspace." "set-agent-mode";
        31 "desktop.personalize" "Wallpaper and appearance" ["wallpaper and appearance","personalize","personalise","personalize my desktop"] "open Wallpaper and appearance." "active-category=0";
        32 "desktop.search" "Find a setting" ["find a setting","settings search","search settings","keyboard shortcuts","shortcuts"] "use Ctrl+F to find a setting. Escape clears the search." "";
    }
    3 => "Network" {
        40 "network.connection" "Current connection" ["connection","current connection","network status","online status","connection status"] "read the current connection at the top." "";
        41 "network.ip" "IP address" ["ip","ip address","local ip","local ip address","computer's ip address"] "look at IP address." "";
        42 "network.manager" "Network manager" ["wifi","wi-fi","wireless","ethernet","wired","network manager","wi-fi settings","wifi settings","wireless network","network connection","connect to wi-fi","connect to wifi"] "open Network manager to manage connections." "open-network";
        43 "network.search" "Web search" ["web search","web searches","search engine","searxng","search provider","web search provider"] "review Web search and its SearXNG address and test options." "choose save test url-edited";
    }
    4 => "Accounts" {
        50 "accounts.add" "Add account" ["add account","add an account","add a subscription","vendor sign in","vendor account","subscription","subscriptions","sign in to codex","sign in to claude","sign in to gemini"] "choose Add account for a vendor subscription." "account-add add";
        51 "accounts.manage" "Vendor sign-ins" ["vendor accounts","cli accounts","subscription accounts","claude","gemini","codex","xai","qwen","login","account plan","switch accounts","sign out"] "review each vendor's sign-ins." "account-sign-in account-use sign-in use-account make manage";
        52 "accounts.providers" "AI providers" ["configure ai providers","account keys","provider keys"] "choose Configure beside AI providers." "active-category=1";
        53 "accounts.minds" "Minds" ["account minds","minds using accounts"] "open Minds to see which one answers." "active-category=8";
    }
    5 => "Privacy & Security" {
        60 "privacy.incognito" "Incognito" ["incognito","incognito mode","pause memory","pause new memories","pause memories","privacy settings"] "review Incognito for this session." "toggle-incognito-mode";
        61 "privacy.quiet" "Do Not Disturb" ["do not disturb","dnd","mute notifications","notification interruptions","silence notifications"] "use Do Not Disturb to mute interruptions." "toggle-dnd-mode";
        62 "privacy.commands" "Plain commands without AI" ["plain commands","plain commands without ai","commands without ai","instant commands"] "look for Plain commands without AI." "toggle-plain-commands";
        67 "privacy.aloud" "Answer aloud when I ask aloud" ["answer aloud","read aloud","read answers aloud","speak answers","voice answers","talk back","speak back","answers by voice"] "look for Answer aloud when I ask aloud." "toggle-answer-aloud aloud-shown";
        101 "privacy.voice" "Voice" ["voice","answer voice","natural voice","heart","lessac","try the voice","try it","how it sounds"] "look for Voice, and press Try it." "try-aloud";
        63 "privacy.resident" "Resident" ["resident","resident mode","resident experimental"] "look for Resident (experimental)." "toggle-resident";
        64 "privacy.lock" "Lock when away" ["lock when away","auto lock","auto-lock","idle lock","idle timeout","lock timeout","screen lock","lock screen timeout","automatic lock","lock","lock screen","screen timeout"] "review Lock when away." "cycle-auto-lock";
        65 "privacy.permissions" "Permissions" ["permissions","app permissions","pending permissions","outstanding requests","permission requests"] "review Permissions." "navigate-to(28)";
        66 "privacy.window" "Always allowed windows" ["always allow","allowed windows","window access","window permissions","always allowed windows"] "review the window access list below Permissions." "refresh remove";
    }
    6 => "System" {
        70 "system.version" "Yantrik OS version" ["version","os version","yantrik os version","system version","desktop version"] "read the version in the Yantrik OS row." "";
        71 "system.display" "Display" ["display","current display","display information","display size"] "read the current resolution in Display." "";
        72 "system.monitor" "System monitor" ["system monitor","monitor","cpu","processor","memory usage","running processes","disk usage","storage","storage on this computer","ram usage"] "open System monitor." "navigate-to(10)";
        73 "system.notifications" "Notifications" ["notification center","notification centre","notifications list","notification history","past notifications"] "open Notifications to review messages and requests." "navigate-to(9)";
        74 "system.about" "About this device" ["about","about this device","device information","system information","device info","installation details","device details"] "open About this device." "navigate-to(16)";
    }
    7 => "Skills" {
        80 "skills.search" "Search skills" ["skills","search skills","skill store","find skills","installed skills","extensions","capabilities"] "use Search skills to find a skill." "search-skills";
        81 "skills.category" "Skill categories" ["skill category","skill categories","filter skills"] "choose a category below the search field." "filter-skill-category filter-category";
        82 "skills.enabled" "Enabled skills" ["enable skills","disable skills","skill access","skill permissions","enabled skills"] "review the switch on each installed skill." "toggle-skill";
    }
    8 => "Minds" {
        90 "minds.active" "Active mind" ["active mind","default mind","assistant","minds","harnesses","hermes","which mind answers","which mind answers me","mind that answers","install a mind","start a mind","use a provider","revert provider","use yantrik models"] "review the available minds and their setup buttons." "apply-provider cancel-provider configure-harness install-harness plan-provider revert-provider start-harness use-harness use-own-models";
        91 "minds.initiative" "Quiet initiative" ["initiative","quiet initiative","interruptions","initiative cards"] "look for Quiet initiative in Initiative." "set-quiet";
        92 "minds.hours" "Quiet hours" ["quiet hours","quiet times","quiet time","hours without interruptions"] "set the times beside Quiet hours." "next-quiet-hours";
        93 "minds.briefs" "Meeting briefs" ["meeting brief","meeting briefs","meeting preparation"] "review Meeting briefs in Initiative." "set-meeting-briefs";
        94 "minds.brain" "Brain" ["brain","brain moments","calendar awareness"] "review Brain in Initiative." "set-brain";
        95 "minds.next" "Prepare for what's next" ["prepare for what's next","prepare for what’s next","next event","event preparation"] "review Prepare for what's next in Initiative." "set-prepare";
        96 "minds.prepare" "Prepare for me" ["prepare for me","first drafts","research and first drafts","automatic research"] "review Prepare for me in Initiative." "research-ask research-off set-prepare-for-me";
        97 "minds.mail" "Start work from my mail" ["start work from my mail","mail sense","mail automation","work from my email"] "review Start work from my mail in Initiative." "mail-sense-cancel mail-sense-confirm mail-sense-switch";
        98 "minds.notices" "Initiative notices" ["notices","initiative notices","initiative reminders","inbox only","inbox notices"] "review the individual notice choices in Initiative." "set-family";
        99 "minds.questions" "Questions you switched off" ["questions you switched off","disabled questions","ask again","questions i switched off"] "review Questions you switched off in Initiative." "allow-question";
        100 "minds.names" "Mind names" ["mind names","mind identity","who each mind's name belongs to"] "review who each mind’s name belongs to." "forget";
    }
    9 => "Phone" {
        110 "phone.link" "Link your Telegram account" ["link your telegram account","link your phone","link my phone","link a phone","unlink my phone","phone link","telegram","telegram bot","ask from my phone","bot key"] "paste your Telegram bot's key and send the bot the code that is shown." "connect new-code unlink";
    }
}

pub const PAIRS: &[(&[&str], i32, i32, &str)] = &[
    (
        &[
            "appearance",
            "light or dark",
            "dark or light",
            "dark or light mode",
            "light or dark mode",
        ],
        2,
        3,
        "In Settings, under Appearance, do you mean Dark or Light?",
    ),
    (
        &["notifications", "notification settings"],
        61,
        73,
        "Do you mean Do Not Disturb or Notifications?",
    ),
    (
        &["model", "ai model"],
        19,
        22,
        "Do you mean the companion model or the decision model?",
    ),
    (
        &["account", "accounts"],
        50,
        17,
        "Do you mean Add account or AI accounts?",
    ),
    (
        &["agent"],
        30,
        90,
        "Do you mean Your workspace or Active mind?",
    ),
];

pub fn numbered(target: i32) -> Option<&'static Place> {
    PLACES.iter().find(|p| p.target == target)
}

pub fn search(query: &str) -> Vec<i32> {
    let query = query.trim().to_lowercase();
    let exact = PLACES.iter().find(|p| p.words.contains(&query.as_str()));
    if let Some(p) = exact {
        return vec![p.page];
    }
    if let Some((_, a, b, _)) = PAIRS
        .iter()
        .find(|(words, ..)| words.contains(&query.as_str()))
    {
        let mut ids: Vec<_> = [*a, *b]
            .into_iter()
            .filter_map(numbered)
            .map(|p| p.page)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        return ids;
    }
    PAGES
        .iter()
        .enumerate()
        .filter_map(|(i, page)| {
            let mut names = page.to_lowercase();
            // Legacy sidebar terms for the System page. These are not controls
            // on that page and must never claim a match in the question lane.
            if i == 6 {
                names.push_str(" devices packages updates");
            }
            for p in PLACES.iter().filter(|p| p.page == i as i32) {
                names.push(' ');
                names.push_str(&p.name.to_lowercase());
                names.push(' ');
                names.push_str(&p.words.join(" "));
            }
            query
                .split_whitespace()
                .all(|w| names.contains(w))
                .then_some(i as i32)
        })
        .collect()
}

// Scan the change callbacks in each real page, including nested panels. Repeated
// account, vendor, skill and mind controls are registered once per family.
#[cfg(test)]
mod coverage {
    use super::*;
    // Both crates/yantrik-ui and tests/settings-core compile this module.
    const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../crates/yantrik-ui-slint/ui/");
    fn check(page: i32, src: &str) {
        for line in src.lines() {
            let code = line.split("//").next().unwrap();
            for (i, _) in code.match_indices('.') {
                let owner = code[..i]
                    .rsplit(|c: char| !c.is_alphanumeric() && c != '-')
                    .next()
                    .unwrap();
                if owner != "root" && !owner.starts_with(char::is_uppercase) {
                    continue;
                }
                let tail = &code[i + 1..];
                let name = tail
                    .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
                    .next()
                    .unwrap();
                let action = if name == "active-category" && tail.starts_with("active-category=") {
                    tail.split(';').next().unwrap()
                } else if name == "navigate-to" {
                    tail.split_inclusive(')').next().unwrap()
                } else if tail[name.len()..].trim_start().starts_with('(') {
                    name
                } else {
                    continue;
                };
                if matches!(
                    action,
                    "accounts-shown"
                        | "harness-state-color"
                        | "harness-state-tint"
                        | "retry-save"
                        | "glyph"
                        | "manual-scroll"
                        | "pressed"
                        | "clicked"
                        // The page itself: shown, and its own helpers.
                        | "shown"
                        | "make"
                        | "use-picture"
                        | "picked"
                        | "written"
                        | "chosen"
                ) {
                    continue;
                }
                assert!(
                    PLACES.iter().any(
                        |p| p.page == page && p.actions.split_whitespace().any(|a| a == action)
                    ),
                    "Register {action} on {} in setting_index.rs: {line}",
                    PAGES[page as usize]
                );
            }
        }
    }

    #[test]
    fn every_settings_page_registers_its_change_callbacks() {
        let read = |name: &str| std::fs::read_to_string(format!("{ROOT}{name}.slint")).unwrap();
        let pages = read("settings");
        let mut seen = std::collections::BTreeSet::new();
        for part in pages.split("if root.active-category == ").skip(1) {
            let page = part
                .split_whitespace()
                .next()
                .unwrap()
                .parse::<i32>()
                .unwrap();
            seen.insert(page);
            check(page, part);
        }
        assert_eq!(seen.len(), PAGES.len());
        for (page, name) in [
            (0, "components/appearance_page"),
            (1, "add_provider_panel"),
            (1, "components/decision_model"),
            (1, "components/ai_accounts_card"),
            (1, "components/free_ai_card"),
            (3, "components/web_search_card"),
            (4, "components/minds_panel"),
            (5, "components/ask_window_always"),
            (7, "skill_store"),
            (8, "components/initiative_settings"),
            (9, "components/phone_card"),
        ] {
            check(page, &read(name));
        }
    }
}
