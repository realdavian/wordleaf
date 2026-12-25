//! Translating the texts of a document with a model: what is asked, how the marks of a text travel, what is
//! checked in an answer, and the step that does it. Which model answers is an [`ITranslationEngine`].

mod answer_check;
mod division;
mod engine;
mod estimate;
mod glossary;
mod helper_engine;
mod known_services;
mod languages;
mod listed_models;
mod marks_as_tags;
mod number_comparison;
mod number_words;
mod numbered_group;
mod pattern;
mod profile;
mod sentences;
mod service_engine;
mod step;
mod trying;

pub use engine::{Answer, Deliver, Ended, ITranslationEngine, Refused};
pub use estimate::tokens_for;
pub use glossary::{Glossary, GlossaryProblem};
pub use helper_engine::HelperEngine;
pub use known_services::{KNOWN_SERVICES, KnownService};
pub use languages::{Language, LanguagesOfModel};
pub use marks_as_tags::{Tagged, tagged};
pub use profile::{HY_MT3, LARGE_MODEL, MODEL_ON_THIS_COMPUTER, ModelProfile};
pub use service_engine::{Service, ServiceEngine, Tokens};
pub use step::{GLOSSARY, MODEL, Model, TRANSLATE, translate_step, translate_step_with};
pub use trying::small_translation;
