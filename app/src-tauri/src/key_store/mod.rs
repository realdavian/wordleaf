//! Keys are kept in the password store of the system: the Keychain on a Mac, the Credential Manager on Windows, the
//! Secret Service on Linux.

#[cfg_attr(target_os = "macos", path = "mac.rs")]
#[cfg_attr(not(target_os = "macos"), path = "elsewhere.rs")]
mod system;

pub(crate) use system::SystemKeyStore;

/// What the entries are called there. Each is for the host of a service.
const SERVICE: &str = "Wordleaf";
