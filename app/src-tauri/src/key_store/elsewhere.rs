//! The Credential Manager and the Secret Service.

use keyring::{Entry, Error};
use network_access::ServiceKey;
use user_settings::{IKeyStore, KeyStoreProblem};

use super::SERVICE;

#[derive(Default)]
pub(crate) struct SystemKeyStore;

impl IKeyStore for SystemKeyStore {
    fn key(&self, host: &str) -> Result<Option<ServiceKey>, KeyStoreProblem> {
        match entry(host)?.get_password() {
            Ok(key) => Ok(ServiceKey::new(&key)),
            Err(Error::NoEntry) => Ok(None),
            Err(_) => Err(problem("The key could not be read from")),
        }
    }

    fn save(&self, host: &str, key: &ServiceKey) -> Result<(), KeyStoreProblem> {
        let saved = entry(host)?.set_password(key.secret());
        saved.map_err(|_| problem("The key could not be saved in"))
    }

    fn remove(&self, host: &str) -> Result<(), KeyStoreProblem> {
        match entry(host)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(_) => Err(problem("The key could not be removed from")),
        }
    }
}

fn entry(host: &str) -> Result<Entry, KeyStoreProblem> {
    Entry::new(SERVICE, host).map_err(|_| problem("The key could not be looked up in"))
}

/// Nothing of the error itself is passed on: some hold what was read.
fn problem(what: &str) -> KeyStoreProblem {
    KeyStoreProblem(format!(
        "{what} the password store of the system. Allow the app to use it and try again."
    ))
}
