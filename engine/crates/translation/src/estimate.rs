//! What a document will take, before it is sent.

use document_steps::{DocumentText, texts_to_translate};

use crate::{ModelProfile, Tokens};

/// A translation often takes a little more tokens than its original, and some paragraphs are asked for twice.
const RECEIVED_FOR_EACH_SENT: f64 = 1.5;

/// The tags around a paragraph.
const FOR_EACH_TEXT: u64 = 15;

/// About how many tokens it takes to translate the document, rather more than fewer.
pub fn tokens_for(document: &DocumentText, profile: &ModelProfile) -> Tokens {
    let (mut texts, mut size) = (0_u64, 0_u64);
    for (_, text) in texts_to_translate(document) {
        texts += 1;
        size += u64::from(profile.size_of(&text.plain_text())) + FOR_EACH_TEXT;
    }
    if texts == 0 {
        return Tokens::default();
    }
    let requests =
        (texts.div_ceil(profile.texts_at_once as u64)).max(size.div_ceil(profile.size_at_once));
    let instruction = u64::from(profile.size_of(profile.instruction()));
    Tokens {
        sent: size + requests * instruction,
        received: (size as f64 * RECEIVED_FOR_EACH_SENT) as u64,
    }
}
