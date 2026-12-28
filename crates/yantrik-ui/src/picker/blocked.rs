//! Only a restriction the picker cannot resolve gets a banner.
use crate::ai_accounts::{account::Account, forwarded, store::Catalogue};

pub fn private_only(catalogue: &Catalogue, accounts: &[Account], private: bool) -> bool {
    if !private { return false; }
    let answers = forwarded::load(&forwarded::path());
    catalogue.models().filter(|m| super::menu::chat_model(&m.model)).all(|m| {
        !accounts.iter().any(|a| a.id == m.account && a.local && !crate::gateway::forwards::listed(a, m, &answers).forwards)
    })
}
