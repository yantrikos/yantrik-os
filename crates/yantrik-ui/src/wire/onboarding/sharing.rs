//! The sharing page speaks for one pick. Keep the target it described, separately
//! from editable provider labels and the saved default for ordinary accounts.
use super::{lock, ModelChoice, ProviderStore, ProviderStoreEntry, Sharing, BRIDGE, PENDING};
use crate::{
    ai_accounts,
    gateway::forwards::{self, Destination},
    App,
};
use std::cell::RefCell;

struct Pick {
    entry: String,
    account: String,
    address: String,
    model: String,
    destination: Option<Destination>,
    remote: Option<bool>,
}

impl Pick {
    fn matches(&self, a: &ai_accounts::account::Account, entry: &ProviderStoreEntry) -> bool {
        self.entry == entry.id && self.model == entry.model && self.account == a.id && self.address == a.base_url
    }
}

thread_local! {
    static REMOTE: RefCell<Vec<(String, bool)>> = const { RefCell::new(Vec::new()) };
    static PICK: RefCell<Option<Pick>> = const { RefCell::new(None) };
}

pub(super) fn reset(ui: &App) {
    PICK.with(|p| p.take());
    REMOTE.with(|r| r.take());
    ui.set_fr_forward_line(Default::default());
    ui.set_fr_sharing_words(Default::default());
}

pub(super) fn listed(models: &[ModelChoice]) {
    REMOTE.with(|r| r.replace(models.iter().filter_map(|m| Some((m.id.clone(), m.remote?))).collect()));
}

pub(super) fn prepare(ui: &App, entry: &ProviderStoreEntry) {
    // Mirror save_primary's order. Two entries can have the same display name.
    let mut store = ProviderStore::load();
    store.entries.retain(|e| e.id != entry.id);
    store.entries.push(entry.clone());
    let pick = forwards::saved(entry, &store.entries).map(|a| {
        let remote = REMOTE.with(|r| {
            use crate::ai_accounts::models::ollama_name;
            r.borrow().iter().find(|(id, _)| ollama_name(id) == ollama_name(&entry.model)).map(|(_, remote)| *remote)
        });
        let destination = Destination::with_origin(&a, &entry.model, remote);
        Pick { entry: entry.id.clone(), account: a.id, address: a.base_url, model: entry.model.clone(), destination, remote }
    });
    let line = pick.as_ref().and_then(|p| p.destination.as_ref()).map(|d| d.line.clone()).unwrap_or_default();
    PICK.with(|p| p.replace(pick));
    ui.set_fr_forward_line(line.into());
    ui.set_fr_sharing_words(Default::default());
    ui.set_fr_pick(ui.get_fr_pick().wrapping_add(1));
}

pub(super) fn save(choice: Sharing) -> Result<(), String> {
    let changed = "the model changed, please choose it again";
    let entry = lock(&PENDING).clone().ok_or(changed)?;
    let store = ProviderStore::load();
    let saved = store.primary().filter(|p| p.id == entry.id && p.model == entry.model && p.base_url == entry.base_url).ok_or(changed)?;
    let a = forwards::saved(saved, &store.entries).ok_or(changed)?;
    PICK.with(|pick| {
        let pick = pick.borrow();
        let p = pick.as_ref().filter(|p| p.matches(&a, saved)).ok_or(changed)?;
        if p.destination.is_none() {
            if Destination::with_origin(&a, &p.model, p.remote).is_some() {
                return Err(changed.into());
            }
            return super::apply_sharing(choice);
        }
        let target = p.destination.as_ref().ok_or(changed)?;
        let answer = match choice {
            Sharing::Share => yantrik_gateway::Sharing::Share,
            Sharing::Off => yantrik_gateway::Sharing::Off,
            Sharing::PrivateLane => {
                let accounts = ai_accounts::accounts();
                let choices = ai_accounts::onboarding::private_lane_choices()
                    .into_iter()
                    .filter_map(|m| {
                        let url = &accounts.iter().find(|a| a.id == m.account)?.base_url;
                        Some((m.id, url.clone()))
                    })
                    .collect::<Vec<_>>();
                let lane = super::lane_model(&choices).ok_or("choose a model on this computer first")?;
                ai_accounts::consent::set_lane(&ai_accounts::consent::path(), Some(&lane))?;
                yantrik_gateway::Sharing::Lane
            }
        };
        target.remember(answer)?;
        if let Some(bridge) = BRIDGE.get() {
            crate::direct::refresh(bridge);
        }
        Ok(())
    })
}

#[test]
fn ask_once_continue_is_bound_to_the_pick_and_leaves_the_default_alone() {
    let _h = crate::test_home::Home::new("onboarding_forwarded");
    let mut entry = ProviderStoreEntry {
        id: "first".into(),
        name: "Office".into(),
        provider_type: "ollama".into(),
        base_url: "http://127.0.0.1:11434".into(),
        model: "one:cloud".into(),
        api_key: None,
        api_key_ref: None,
        unmigrated_key: None,
        auth_type: "none".into(),
        is_primary: true,
        is_fallback: false,
    };
    let mut store = ProviderStore { entries: vec![entry.clone()] };
    store.save().unwrap();
    let a = forwards::saved(&entry, &store.entries).unwrap();
    let to = Destination::new(&a, &entry.model).unwrap();
    PICK.with(|p| {
        p.replace(Some(Pick {
            entry: entry.id.clone(),
            account: a.id,
            address: a.base_url,
            model: entry.model.clone(),
            destination: Some(to.clone()),
            remote: None,
        }))
    });
    *lock(&PENDING) = Some(entry.clone());
    assert_eq!(to.answer(), None);
    let path = ai_accounts::consent::path();
    let before = std::fs::read(&path).ok();
    save(Sharing::Share).unwrap();
    assert_eq!(to.answer(), Some(yantrik_gateway::Sharing::Share));
    assert_eq!(std::fs::read(&path).ok(), before);
    entry.model = "two:cloud".into();
    *lock(&PENDING) = Some(entry.clone());
    store.entries = vec![entry];
    store.save().unwrap();
    assert!(save(Sharing::Off).is_err());
    assert_eq!(to.answer(), Some(yantrik_gateway::Sharing::Share));
    *lock(&PENDING) = None;
    PICK.with(|p| p.take());
}
