use document_model::MarkedText;
use serde::{Deserialize, Serialize};

/// The translation of one text, as a translating step hands it over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Translated {
    /// Nothing was found wrong with it.
    Sound(MarkedText),
    /// It is used, and the user is told what may be wrong with it, each in a sentence.
    Doubtful {
        text: MarkedText,
        doubts: Vec<String>,
    },
}

impl Translated {
    pub fn new(text: MarkedText, doubts: Vec<String>) -> Self {
        if doubts.is_empty() {
            Self::Sound(text)
        } else {
            Self::Doubtful { text, doubts }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_by_itself_is_a_translation_without_doubts() -> serde_json::Result<()> {
        let text = MarkedText::from("Eins");
        let sound = Translated::new(text.clone(), vec![]);
        let doubtful = Translated::new(text.clone(), vec!["It leaves out the number 5.".into()]);

        assert_eq!(
            serde_json::to_string(&sound)?,
            serde_json::to_string(&text)?
        );
        for translated in [sound, doubtful] {
            let saved = serde_json::to_string(&translated)?;
            assert_eq!(serde_json::from_str::<Translated>(&saved)?, translated);
        }
        assert!(serde_json::from_str::<Translated>("{\"text\": 5}").is_err());
        Ok(())
    }
}
