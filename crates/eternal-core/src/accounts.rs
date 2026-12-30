//! Every account kept on this computer and which one is in use.
//!
//! `account/accounts.json` has the list, with the sessions sealed. The Conta Eternal in use
//! also stays in `account.dat` and the nickname in `state.json`, where previous versions
//! read them.

use crate::account::{self, Account, EternalSession, MicrosoftSession, valid_nickname};
use crate::journal;
use crate::paths::Paths;
use crate::platform;
use crate::skins;
use crate::state;
use anyhow::{Context, Result};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::PathBuf;

#[derive(Default, Serialize, Deserialize)]
struct Saved {
    /// The [`Account::key`] of the one in use.
    current: Option<String>,
    #[serde(default)]
    accounts: Vec<Entry>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Entry {
    Nickname { name: String },
    Eternal { name: String, uuid: String, client_token: String, access_token: String },
    Microsoft { name: String, uuid: String, client_id: String, access_token: String, refresh_token: String, expires: u64 },
}

fn seal(secret: &str) -> Result<String> {
    Ok(BASE64_STANDARD.encode(platform::seal(secret.as_bytes())?))
}

/// A folder that came from another computer cannot be opened here. The account stays in the
/// list with no session, so using it asks to sign in again.
fn unseal(sealed: &str) -> String {
    let secret = BASE64_STANDARD.decode(sealed).ok().and_then(|bytes| platform::unseal(&bytes).ok());
    let secret = secret.and_then(|bytes| String::from_utf8(bytes).ok()).unwrap_or_default();
    journal::hide(&secret);
    secret
}

impl Entry {
    fn new(account: &Account) -> Result<Self> {
        Ok(match account.clone() {
            Account::Nickname(name) => Self::Nickname { name },
            Account::Eternal(EternalSession { name, uuid, access_token, client_token }) => {
                Self::Eternal { name, uuid, client_token, access_token: seal(&access_token)? }
            }
            Account::Microsoft(MicrosoftSession { name, uuid, access_token, client_id, refresh_token, expires }) => {
                Self::Microsoft { name, uuid, client_id, access_token: seal(&access_token)?, refresh_token: seal(&refresh_token)?, expires }
            }
        })
    }

    fn open(self) -> Account {
        match self {
            Self::Nickname { name } => Account::Nickname(name),
            Self::Eternal { name, uuid, client_token, access_token } => {
                Account::Eternal(EternalSession { name, uuid, client_token, access_token: unseal(&access_token) })
            }
            Self::Microsoft { name, uuid, client_id, access_token, refresh_token, expires } => Account::Microsoft(MicrosoftSession {
                name,
                uuid,
                client_id,
                access_token: unseal(&access_token),
                refresh_token: unseal(&refresh_token),
                expires,
            }),
        }
    }

    fn key(&self) -> String {
        match self {
            Self::Nickname { name } => account::key("nickname", name),
            Self::Eternal { uuid, .. } => account::key("eternal", uuid),
            Self::Microsoft { uuid, .. } => account::key("microsoft", uuid),
        }
    }
}

impl Saved {
    fn place(&self, key: &str) -> Option<usize> {
        self.accounts.iter().position(|entry| entry.key() == key)
    }

    /// Adds the account, or replaces what was known about it.
    fn put(&mut self, account: &Account) -> Result<()> {
        let entry = Entry::new(account)?;
        match self.place(&account.key()) {
            Some(place) => self.accounts[place] = entry,
            None => self.accounts.push(entry),
        }
        Ok(())
    }
}

fn file(paths: &Paths) -> PathBuf {
    paths.account().join("accounts.json")
}

fn read(paths: &Paths) -> Result<Saved> {
    let mut saved: Saved = match std::fs::read(file(paths)) {
        Ok(bytes) => serde_json::from_slice(&bytes).context("A lista de contas (accounts.json) não pôde ser lida.")?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return previous(paths),
        Err(error) => return Err(error.into()),
    };
    // The previous launcher may have signed in, or renewed the session, since then.
    if let Some(session) = account::load_session(paths) {
        saved.put(&Account::Eternal(session))?;
    }
    Ok(saved)
}

/// What versions without a list kept: one Conta Eternal and one nickname.
fn previous(paths: &Paths) -> Result<Saved> {
    let nickname = state::read(paths, "nickname").and_then(|value| value.as_str().map(str::to_owned)).filter(|name| valid_nickname(name));
    let chose_nickname = state::read(paths, "accountKind").is_some_and(|kind| kind == "nickname");
    let session = account::load_session(paths).map(Account::Eternal);
    let nickname = nickname.filter(|_| chose_nickname || session.is_none()).map(Account::Nickname);
    let mut saved = Saved::default();
    for account in session.iter().chain(&nickname) {
        saved.put(account)?;
        saved.current = Some(account.key());
    }
    Ok(saved)
}

/// One change at a time, even with two launchers open.
fn change(paths: &Paths, change: impl FnOnce(&mut Saved) -> Result<()>) -> Result<()> {
    std::fs::create_dir_all(paths.cache())?;
    let lock = File::create(paths.cache().join("accounts.lock"))?;
    lock.lock()?;
    let mut saved = read(paths)?;
    change(&mut saved)?;
    platform::write_private(&file(paths), &serde_json::to_vec_pretty(&saved)?)
}

/// The accounts, in the order they were added, and the one in use.
pub fn load(paths: &Paths) -> (Vec<Account>, Option<Account>) {
    let first_time = !file(paths).exists();
    let saved = read(paths).unwrap_or_else(|error| {
        log::error!(target: "conta", "{error:#}");
        previous(paths).unwrap_or_default()
    });
    let current = saved.current.as_deref().and_then(|key| saved.place(key));
    let accounts: Vec<_> = saved.accounts.into_iter().map(Entry::open).collect();
    let current = current.map(|place| accounts[place].clone());
    if first_time && let Some(account) = &current {
        let kept = change(paths, |_| Ok(())).and_then(|()| skins::adopt(paths, account));
        if let Err(error) = kept {
            log::warn!(target: "conta", "As contas de antes não foram para a lista: {error:#}");
        }
    }
    (accounts, current)
}

/// Uses an account from now on, adding it when it is new. What it brings replaces the session
/// that was kept, so one that was here before should come from [`newest`].
pub fn choose(paths: &Paths, account: &Account) -> Result<()> {
    change(paths, |saved| {
        saved.put(account)?;
        saved.current = Some(account.key());
        Ok(())
    })?;
    log::info!(target: "conta", "Conta em uso: {} ({})", account.name(), account.kind());
    match account {
        Account::Nickname(name) => {
            state::write(paths, "nickname", name.as_str().into())?;
            state::write(paths, "accountKind", "nickname".into())
        }
        Account::Eternal(session) => {
            account::save_session(paths, session)?;
            state::write(paths, "accountKind", "eternal".into())
        }
        Account::Microsoft(_) => state::write(paths, "accountKind", "microsoft".into()),
    }
}

/// The account with the newest session it had, which another part may have renewed.
pub fn newest(paths: &Paths, account: &Account) -> Account {
    let known = read(paths).ok().and_then(|saved| saved.place(&account.key()).map(|place| saved.accounts[place].clone()));
    known.map_or_else(|| account.clone(), Entry::open)
}

/// Keeps a renewed session. An account removed in the meantime does not come back.
pub fn renew(paths: &Paths, account: &Account) -> Result<()> {
    change(paths, |saved| {
        if saved.place(&account.key()).is_none() {
            return Ok(());
        }
        if let Account::Eternal(session) = account
            && account::load_session(paths).is_some_and(|old| old.uuid == session.uuid)
        {
            account::save_session(paths, session)?;
        }
        saved.put(account)
    })
}

/// Takes an account out of the computer. When it was the one in use, the first of the others
/// takes its place. Returns it with its last session, for [`Account::revoke`].
pub fn forget(paths: &Paths, account: &Account) -> Result<Account> {
    let last = newest(paths, account);
    let mut next = None;
    change(paths, |saved| {
        // First, or it would come back from there.
        if let Account::Eternal(session) = account
            && account::load_session(paths).is_some_and(|old| old.uuid == session.uuid)
        {
            std::fs::remove_file(account::session_file(paths))?;
        }
        saved.accounts.retain(|entry| entry.key() != account.key());
        if saved.current.as_ref() == Some(&account.key()) {
            next = saved.accounts.first().cloned();
            saved.current = next.as_ref().map(Entry::key);
        }
        Ok(())
    })?;
    log::info!(target: "conta", "Conta removida deste computador: {} ({})", account.name(), account.kind());
    if let Account::Nickname(name) = account {
        skins::take_off(paths, account)?;
        if state::read(paths, "nickname").is_some_and(|old| old == name.as_str()) {
            state::write(paths, "nickname", serde_json::Value::Null)?;
        }
    }
    if let Some(next) = next {
        choose(paths, &next.open())?;
    }
    Ok(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::offline_uuid;
    use crate::state::scratch;

    fn nickname(name: &str) -> Account {
        Account::Nickname(name.into())
    }

    fn eternal(name: &str, token: &str) -> Account {
        Account::Eternal(EternalSession {
            name: name.into(),
            uuid: offline_uuid(name),
            access_token: token.into(),
            client_token: "cliente".into(),
        })
    }

    fn microsoft(name: &str, token: &str) -> Account {
        Account::Microsoft(MicrosoftSession {
            name: name.into(),
            uuid: offline_uuid(name),
            access_token: token.into(),
            client_id: "aplicativo".into(),
            refresh_token: format!("renovar-{token}"),
            expires: 1_800_000_000,
        })
    }

    #[test]
    fn keeps_several_of_every_kind() {
        let paths = scratch("accounts");
        assert_eq!(load(&paths), (Vec::new(), None));
        let all = [
            nickname("Steve"),
            nickname("Alex"),
            nickname("steve"),
            microsoft("Primeira", "segredo-um-123"),
            microsoft("Segunda", "segredo-dois-123"),
            eternal("Steve", "segredo-tres-123"),
        ];
        for account in &all {
            choose(&paths, account).unwrap();
        }
        assert_eq!(load(&paths), (all.to_vec(), Some(all[5].clone())));
        // Choosing one that is already there changes neither the order nor the number.
        choose(&paths, &all[1]).unwrap();
        assert_eq!(load(&paths), (all.to_vec(), Some(all[1].clone())));

        let text = std::fs::read_to_string(file(&paths)).unwrap();
        for secret in ["segredo-um", "segredo-dois", "segredo-tres", "renovar-"] {
            assert!(!text.contains(secret), "{secret}");
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file(&paths).metadata().unwrap().permissions().mode() & 0o777, 0o600);
        }
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn removing_one_leaves_the_others() {
        let paths = scratch("forget");
        for account in [nickname("Steve"), eternal("Alex", "segredo-alex-1"), eternal("Bia", "segredo-bia-1")] {
            choose(&paths, &account).unwrap();
        }
        let bia = eternal("Bia", "segredo-bia-1");
        assert_eq!(forget(&paths, &bia).unwrap(), bia);
        // The previous launcher must not bring it back.
        assert!(!account::session_file(&paths).exists());
        let (list, current) = load(&paths);
        assert_eq!((list.len(), current), (2, Some(nickname("Steve"))));
        // One that was not in use does not change who is playing.
        forget(&paths, &eternal("Alex", "segredo-alex-1")).unwrap();
        assert_eq!(load(&paths), (vec![nickname("Steve")], Some(nickname("Steve"))));
        forget(&paths, &nickname("Steve")).unwrap();
        assert_eq!(load(&paths), (Vec::new(), None));
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn a_renewed_session_replaces_the_old_one() {
        let paths = scratch("renew");
        choose(&paths, &eternal("Bia", "segredo-bia-1")).unwrap();
        choose(&paths, &eternal("Alex", "segredo-alex-1")).unwrap();
        // Bia is not the one in use, so what previous versions read stays with Alex.
        renew(&paths, &eternal("Bia", "segredo-bia-2")).unwrap();
        renew(&paths, &eternal("Alex", "segredo-alex-2")).unwrap();
        assert_eq!(newest(&paths, &eternal("Bia", "velho")), eternal("Bia", "segredo-bia-2"));
        assert_eq!(newest(&paths, &eternal("Alex", "velho")), eternal("Alex", "segredo-alex-2"));
        assert_eq!(account::load_session(&paths).unwrap().name, "Alex");
        renew(&paths, &eternal("Outra", "segredo-outra")).unwrap();
        assert_eq!(load(&paths).0.len(), 2);
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn what_previous_versions_kept_comes_along() {
        let paths = scratch("previous");
        let Account::Eternal(session) = eternal("Alex", "segredo-alex-1") else { unreachable!() };
        account::save_session(&paths, &session).unwrap();
        state::write(&paths, "nickname", "Steve".into()).unwrap();
        // The nickname is only a leftover of the account when it was not what the player chose.
        assert_eq!(previous(&paths).unwrap().accounts.len(), 1);
        state::write(&paths, "accountKind", "nickname".into()).unwrap();
        state::write(&paths, "nicknameSkin", "Azul.png".into()).unwrap();
        assert_eq!(load(&paths), (vec![Account::Eternal(session), nickname("Steve")], Some(nickname("Steve"))));
        assert!(file(&paths).exists());
        assert_eq!(state::read(&paths, "nicknameSkins").unwrap()["Steve"], "Azul.png");

        // Signing in on the previous launcher adds the account here.
        let Account::Eternal(other) = eternal("Bia", "segredo-bia-1") else { unreachable!() };
        account::save_session(&paths, &other).unwrap();
        assert_eq!(load(&paths).0.len(), 3);
        std::fs::remove_dir_all(&paths.data).unwrap();
    }

    #[test]
    fn a_broken_list_is_not_written_over() {
        let paths = scratch("broken");
        choose(&paths, &nickname("Steve")).unwrap();
        std::fs::write(file(&paths), "{").unwrap();
        assert_eq!(load(&paths).1, Some(nickname("Steve")));
        assert!(choose(&paths, &nickname("Alex")).is_err());
        assert_eq!(std::fs::read_to_string(file(&paths)).unwrap(), "{");
        std::fs::remove_dir_all(&paths.data).unwrap();
    }
}
