use std::fmt;

/// The user's key for a service. It is never printed, and saved only in the password store of the system.
#[derive(Clone, PartialEq, Eq)]
pub struct ServiceKey(String);

impl ServiceKey {
    /// `None` when it is empty or cannot be a key, such as when a whole sentence was pasted.
    pub fn new(key: &str) -> Option<Self> {
        let key = key.trim();
        let can_be_sent = !key.is_empty() && key.chars().all(|c| c.is_ascii_graphic());
        can_be_sent.then(|| Self(key.into()))
    }

    /// The key itself, for the service and for the password store of the system, and for nothing else.
    pub fn secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for ServiceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ServiceKey(hidden)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_loses_the_space_around_it_and_is_never_printed() {
        let key = ServiceKey::new(" sk-abc\n");

        assert_eq!(key.as_ref().map(ServiceKey::secret), Some("sk-abc"));
        assert_eq!(format!("{key:?}"), "Some(ServiceKey(hidden))");
        assert_eq!(ServiceKey::new(" \n"), None);
        assert_eq!(ServiceKey::new("my key"), None);
    }
}
