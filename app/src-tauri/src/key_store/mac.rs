//! The Keychain.
//!
//! macOS hands an entry to the program that made it, and asks the user before any other may read it or write over it.
//! Without a signature by Apple, each version of the app is another program to it. So an entry is never written over,
//! but replaced without a look into it, which takes no question. It belongs to this version then.

use std::sync::{Mutex, PoisonError};

use network_access::ServiceKey;
use security_framework::base::Error;
use security_framework::item::{ItemClass, ItemSearchOptions, Reference, SearchResult};
use security_framework::os::macos::keychain::SecKeychain;
use user_settings::{IKeyStore, KeyStoreProblem};

use super::SERVICE;

/// `errSecItemNotFound`
const NOT_THERE: i32 = -25_300;

pub(crate) struct SystemKeyStore {
    service: &'static str,
    /// Whether macOS may ask is a switch for the whole program.
    one_at_a_time: Mutex<()>,
}

impl Default for SystemKeyStore {
    fn default() -> Self {
        Self {
            service: SERVICE,
            one_at_a_time: Mutex::default(),
        }
    }
}

impl IKeyStore for SystemKeyStore {
    fn key(&self, host: &str) -> Result<Option<ServiceKey>, KeyStoreProblem> {
        let _alone = self.alone();
        let read = || -> Result<Option<String>, Error> {
            match SecKeychain::default()?.find_generic_password(self.service, host) {
                Ok((key, _)) => Ok(Some(String::from_utf8_lossy(&key).into_owned())),
                Err(error) if error.code() == NOT_THERE => Ok(None),
                Err(error) => Err(error),
            }
        };
        let without_a_question = SecKeychain::disable_user_interaction().and_then(|_quiet| read());
        if let Ok(key) = without_a_question {
            return Ok(key.as_deref().and_then(ServiceKey::new));
        }
        // An earlier version has saved it, or the Keychain is locked. macOS asks here.
        let key = read().map_err(|_| problem("read from"))?;
        let key = key.as_deref().and_then(ServiceKey::new);
        if let Some(key) = &key {
            // The user has just allowed it and is not asked again, whichever button they chose. The key is of use also
            // when this fails.
            let _ = self.replace(host, key);
        }
        Ok(key)
    }

    fn save(&self, host: &str, key: &ServiceKey) -> Result<(), KeyStoreProblem> {
        let _alone = self.alone();
        self.replace(host, key).map_err(|_| problem("saved in"))
    }

    fn remove(&self, host: &str) -> Result<(), KeyStoreProblem> {
        let _alone = self.alone();
        self.take_out(host).map_err(|_| problem("removed from"))
    }
}

impl SystemKeyStore {
    fn alone(&self) -> std::sync::MutexGuard<'_, ()> {
        let lock = self.one_at_a_time.lock();
        lock.unwrap_or_else(PoisonError::into_inner)
    }

    fn replace(&self, host: &str, key: &ServiceKey) -> Result<(), Error> {
        self.take_out(host)?;
        let keychain = SecKeychain::default()?;
        keychain.add_generic_password(self.service, host, key.secret().as_bytes())
    }

    /// Finds the entry without what is in it, and removes it.
    fn take_out(&self, host: &str) -> Result<(), Error> {
        let mut search = ItemSearchOptions::new();
        search
            .keychains(&[SecKeychain::default()?])
            .class(ItemClass::generic_password())
            .service(self.service)
            .account(host)
            .load_refs(true);
        let found = match search.search() {
            Err(error) if error.code() == NOT_THERE => return Ok(()),
            found => found?,
        };
        for one in found {
            if let SearchResult::Ref(Reference::KeychainItem(entry)) = one {
                entry.delete();
            }
        }
        Ok(())
    }
}

/// Nothing of the error itself is passed on.
fn problem(what: &str) -> KeyStoreProblem {
    KeyStoreProblem(format!(
        "The key could not be {what} the Keychain. Allow the app to use it and try again."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "uses the Keychain of this computer"]
    fn a_key_is_saved_replaced_and_removed_without_a_question() -> Result<(), KeyStoreProblem> {
        let store = SystemKeyStore {
            service: "Wordleaf Test",
            ..SystemKeyStore::default()
        };
        let _quiet = SecKeychain::disable_user_interaction().map_err(|_| problem("kept from"))?;
        let host = "test.invalid";
        store.remove(host)?;
        assert_eq!(store.key(host)?, None);
        for key in ["first", "second"].into_iter().filter_map(ServiceKey::new) {
            store.save(host, &key)?;
            assert_eq!(store.key(host)?, Some(key));
        }
        store.remove(host)?;
        assert_eq!(store.key(host)?, None);
        store.remove(host)
    }
}
