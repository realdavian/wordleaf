//! Where keys are kept.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use network_access::ServiceKey;

/// The password store did not do what it was asked. The reason is a sentence for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct KeyStoreProblem(pub String);

/// The password store of the system: the Keychain on a Mac, the Credential Manager on Windows. Each key is kept by the
/// host of the service it is for.
pub trait IKeyStore: Send + Sync {
    fn key(&self, host: &str) -> Result<Option<ServiceKey>, KeyStoreProblem>;
    fn save(&self, host: &str, key: &ServiceKey) -> Result<(), KeyStoreProblem>;
    /// Removing a key that is not there is no problem.
    fn remove(&self, host: &str) -> Result<(), KeyStoreProblem>;
}

/// Keeps keys only as long as the program runs, for tests.
#[derive(Default)]
pub struct KeysInMemory(Mutex<HashMap<String, ServiceKey>>);

impl IKeyStore for KeysInMemory {
    fn key(&self, host: &str) -> Result<Option<ServiceKey>, KeyStoreProblem> {
        let keys = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(keys.get(host).cloned())
    }

    fn save(&self, host: &str, key: &ServiceKey) -> Result<(), KeyStoreProblem> {
        let mut keys = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        keys.insert(host.into(), key.clone());
        Ok(())
    }

    fn remove(&self, host: &str) -> Result<(), KeyStoreProblem> {
        let mut keys = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        keys.remove(host);
        Ok(())
    }
}
