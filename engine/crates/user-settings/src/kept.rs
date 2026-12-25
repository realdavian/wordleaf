//! The settings as they stand in the file.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A service of the user's own, with the models of it that they use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnService {
    pub id: String,
    /// What the user calls it.
    pub name: String,
    pub address: String,
    /// As the service calls them.
    pub models: Vec<String>,
    pub has_key: bool,
    /// How the key begins and ends, so that the user knows which one it is without a look into the key store.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_hint: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct Kept {
    pub(crate) own_services: Vec<OwnService>,
    /// By the language they are for.
    pub(crate) glossaries: BTreeMap<String, String>,
    pub(crate) hidden_warnings: BTreeSet<String>,
    pub(crate) last_into: Option<String>,
    pub(crate) last_model: Option<String>,
    /// Off and not on, because the accurate way is the usual one.
    pub(crate) last_reading_was_fast: bool,
    /// Where finished files go. `None` puts each beside its original.
    pub(crate) output_folder: Option<String>,
    /// What files are translated with that are handed over without a window.
    pub(crate) preset_into: Option<String>,
    pub(crate) preset_model: Option<String>,
    /// `None` follows the system.
    pub(crate) appearance: Option<String>,
    /// What reads text in pictures, by its name. `None` leaves that to the app.
    pub(crate) text_recogniser: Option<String>,
    /// Off and not on, so that they are on when nothing was set.
    pub(crate) notifications_off: bool,
    /// What a later version has written, so that going back to this one loses nothing.
    #[serde(flatten)]
    others: Map<String, Value>,
}

impl Kept {
    pub(crate) fn next_id(&self) -> String {
        let mut number = self.own_services.len() + 1;
        while self
            .own_services
            .iter()
            .any(|service| service.id == id_of(number))
        {
            number += 1;
        }
        id_of(number)
    }
}

fn id_of(number: usize) -> String {
    format!("service-{number}")
}
