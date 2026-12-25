//! Reads the list in which a service names its models. Many name everything they have, also what makes pictures or
//! speech, so what cannot answer a text with a text is left out.

use serde_json::Value;

/// In the names of models that are for something else.
const PARTS_OF_OTHER_NAMES: [&str; 16] = [
    "audio",
    "babbage",
    "dall-e",
    "davinci",
    "diffusion",
    "embed",
    "guard",
    "image",
    "moderation",
    "ocr",
    "realtime",
    "rerank",
    "speech",
    "transcribe",
    "video",
    "whisper",
];

/// The same, where the letters alone may also be a part of another word.
const WORDS_OF_OTHER_NAMES: [&str; 14] = [
    "aqa", "asr", "bge", "clip", "flux", "i2v", "live", "lyria", "sora", "stt", "t2v", "tts",
    "veo", "voice",
];

/// The models of a service that can translate, by their names. `None` when `content` is no such list.
pub(crate) fn read(content: &Value) -> Option<Vec<String>> {
    // Together AI sends the list as it is, all others in an object.
    let list = match content.get("data").unwrap_or(content) {
        Value::Array(list) => list.as_slice(),
        // Ollama without any model.
        Value::Null if content.get("data").is_some() => &[],
        _ => return None,
    };
    let named: Vec<(&str, &Value)> = list
        .iter()
        .filter_map(|model| Some((model["id"].as_str()?, model)))
        .collect();
    if named.is_empty() && !list.is_empty() {
        return None;
    }
    let mut names: Vec<String> = named
        .iter()
        .filter(|(name, model)| answers_with_text(name, model))
        // Google puts this before each name, and its own examples leave it out.
        .map(|(name, _)| name.strip_prefix("models/").unwrap_or(name).to_owned())
        .collect();
    names.sort_by_cached_key(|name| name.to_lowercase());
    names.dedup();
    Some(names)
}

/// What the service says of the model counts. Most say nothing; then its name has to do.
fn answers_with_text(name: &str, model: &Value) -> bool {
    if let Some(made) = model["architecture"]["output_modalities"].as_array() {
        return !made.is_empty() && made.iter().all(|kind| kind == "text");
    }
    let said = [
        &model["capabilities"]["completion_chat"],
        &model["supports_chat"],
    ];
    if let Some(can_chat) = said.into_iter().find_map(Value::as_bool) {
        return can_chat;
    }
    match model["type"].as_str() {
        Some("chat" | "language") => return true,
        Some("image" | "video" | "audio" | "embedding" | "moderation" | "rerank" | "code") => {
            return false;
        }
        _ => {}
    }
    let name = name.to_lowercase();
    let mut words = name.split(|letter: char| !letter.is_alphanumeric());
    !PARTS_OF_OTHER_NAMES.iter().any(|part| name.contains(part))
        && !words.any(|word| WORDS_OF_OTHER_NAMES.contains(&word))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use serde_json::json;

    use super::*;

    #[test]
    fn a_list_gives_the_models_for_text_by_name() {
        let list = json!({"object": "list", "data": [
            {"id": "gpt-6-sol"}, {"id": "text-embedding-3-large"}, {"id": "gpt-6-luna"}, {"id": "whisper-1"},
            {"id": "gpt-image-2"}, {"id": "omni-moderation-latest"}, {"id": "gpt-4o-mini-tts"}, {"id": "gpt-6-sol"},
            {"id": "models/gemini-4-neon"}, {"id": "models/gemini-4-neon-live-preview"}, {"id": "Qwen/Qwen4-35B"},
            {"id": "llama-guard-4"}, {"id": "olive-7b"}
        ]});
        assert_eq!(
            read(&list).unwrap(),
            [
                "gemini-4-neon",
                "gpt-6-luna",
                "gpt-6-sol",
                "olive-7b",
                "Qwen/Qwen4-35B"
            ]
        );
    }

    #[test]
    fn what_the_service_says_of_a_model_counts_more_than_its_name() {
        let list = json!([
            {"id": "a-image-writer", "architecture": {"output_modalities": ["text"]}},
            {"id": "b", "architecture": {"output_modalities": ["image", "text"]}},
            {"id": "c", "capabilities": {"completion_chat": true}},
            {"id": "d", "capabilities": {"completion_chat": false}},
            {"id": "e", "supports_chat": false},
            {"id": "f", "type": "chat"},
            {"id": "g", "type": "embedding"},
            {"id": "h", "type": "model", "capabilities": {"batch": {"supported": true}}}
        ]);
        assert_eq!(read(&list).unwrap(), ["a-image-writer", "c", "f", "h"]);
    }

    #[test]
    fn no_models_is_a_list_and_something_else_is_none() {
        assert_eq!(read(&json!({"object": "list", "data": null})), Some(vec![]));
        assert_eq!(read(&json!({"data": []})), Some(vec![]));
        for other in [
            json!({"hello": "world"}),
            json!("text"),
            json!({"data": [1]}),
            json!(null),
        ] {
            assert_eq!(read(&other), None, "{other}");
        }
    }
}
