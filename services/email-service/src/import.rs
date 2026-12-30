//! Legacy companion password accounts (#1022). A successful reply means that
//! the service signed in with the vault value, even on a retry after a crash.

use super::{accounts, keep, vault_id, Account, AccountStore, Doing, MailSecrets, StoreError};
use yantrik_ipc_contracts::email::{AccountSettings, EmailAccountSummary};

/// The usual id is a lossy slug. Neither it nor the address by itself is
/// enough authority to replace a sign-in or try it at another server.
fn existing<'a>(all: &'a [Account], wanted: &Account) -> Result<Option<&'a Account>, StoreError> {
    let mut matches = all.iter().filter(|a| {
        a.id == wanted.id || a.email.trim().eq_ignore_ascii_case(&wanted.email)
    });
    let Some(have) = matches.next() else { return Ok(None) };
    if matches.next().is_some()
        || !have.is_the_same_mailbox(wanted)
        || !have.smtp_server.eq_ignore_ascii_case(&wanted.smtp_server)
        || have.smtp_port != wanted.smtp_port
        || have.held_in_file()
        || have.use_oauth
    {
        return Err(StoreError::Import);
    }
    Ok(Some(have))
}

impl AccountStore {
    /// The probe is a sign-in only. No mail is sent. Release the writer lock
    /// while waiting for the servers, then check both stores again. In particular
    /// a save or removal in Mail during the probe must win.
    pub fn import_password(
        &self,
        form: &AccountSettings,
        probe: impl FnOnce(&Account) -> bool,
    ) -> Result<EmailAccountSummary, StoreError> {
        accounts::refuse_bad_settings(form).map_err(|_| StoreError::Import)?;
        let mut wanted = accounts::password_account(form);
        wanted.clear_secrets();
        let key = vault_id(&wanted.id);
        let secret = MailSecrets::from_settings(form);
        let read = || accounts::load_file(&self.path).map_err(|_| StoreError::Import);
        let value = || self.vault.value(&key).map_err(|e| StoreError::from_vault(e, Doing::Saving));
        let resolve = |a: &Account| {
            let resolved = self.resolve(a.clone())?;
            if MailSecrets::from_account(&resolved) != secret {
                return Err(StoreError::Import);
            }
            Ok(resolved)
        };

        let (account, new, staged) = {
            let _writing = self.lock();
            let all = read()?;
            let have = existing(&all, &wanted)?;
            // An interrupted import may already have left its credential.
            // Never overwrite an unknown vault value, even without a row.
            let staged = have.is_none() && value()?.is_none();
            if staged {
                if let Err(error) = keep(&*self.vault, &key, &secret.to_json()) {
                    // We observed an empty slot under the same writer lock.
                    // A damaged readback must not poison every subsequent retry.
                    let _ = self.vault.remove(&key);
                    return Err(StoreError::from_vault(error, Doing::Saving));
                }
            }
            (resolve(have.unwrap_or(&wanted))?, have.is_none(), staged)
        };

        let verified = probe(&account);
        let _writing = self.lock();
        let mut all = read()?;
        let have = existing(&all, &wanted)?;
        if new != have.is_none() {
            return Err(StoreError::Import);
        }
        resolve(have.unwrap_or(&wanted))?;
        if !verified {
            if staged {
                let _ = self.vault.remove(&key);
            }
            return Err(StoreError::Import);
        }
        if new {
            all.push(wanted.clone());
            accounts::save(&self.path, &all).map_err(|_| StoreError::Import)?;
        }
        let stored = read()?;
        let saved = existing(&stored, &wanted)?.ok_or(StoreError::Import)?;
        Ok(resolve(saved)?.summary())
    }
}
