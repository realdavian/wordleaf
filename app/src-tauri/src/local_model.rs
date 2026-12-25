//! The model that translates on this computer: what it is called, and which files it consists of.

use std::path::{Path, PathBuf};

use network_access::ServiceAddress;
use translation_library::{LocalModel, ModelFile, ModelFiles};

use crate::places::while_worked_on;

/// Its folder among the models.
const FOLDER: &str = "Hy-MT3-1.8B-6bit";
const NAME: &str = "Hy-MT3 1.8B";

/// Where its files are, at one fixed revision, so that they are always the ones named below.
const ADDRESS: &str = "https://huggingface.co/realDavian/Hy-MT3-1.8B-mlx-6bit/resolve/095205c2b7af7c02934bdcb95e7fc85203e92d58";

/// The name of each file, its size and its fingerprint. Small ones first, so that a wrong address shows at once.
const FILES: [(&str, u64, &str); 7] = [
    (
        "chat_template.jinja",
        654,
        "b7491ec0e9c869dfce20f2176758099bf248d979dd05530ede99deb21698acee",
    ),
    (
        "config.json",
        1_688,
        "2f8d75f83fe94d3c2327e369033c2088e99d548928e4786ae7cbec90eacee2be",
    ),
    (
        "generation_config.json",
        221,
        "726f6353ca88628275c13ecab6e7f337c8573a9aa70776eae0bbd3eed6888035",
    ),
    (
        "model.safetensors.index.json",
        57_380,
        "90490ebbb9017f5e34657f4614a3c8813e0d651dea9263d7d98a69f952bb8ae9",
    ),
    (
        "tokenizer_config.json",
        359,
        "9c8fad86305966b62964ad3f4b56d00fb3234141028a31710ca312ba3e417cd9",
    ),
    (
        "tokenizer.json",
        9_527_287,
        "b475bbef1b0b2fd57dcb865332b546475bd1ede2deb3bb91bafd0c047a8a530a",
    ),
    (
        "model.safetensors",
        1_455_512_424,
        "7b746e89a4b744a19f6d0225a230fc1d54898b50dc7aff67e4cf0f38e7780d7f",
    ),
];

pub(crate) fn describe(program: PathBuf, models: &Path) -> LocalModel {
    let address = while_worked_on("WORDLEAF_MODEL_ADDRESS");
    let address = address.as_deref().unwrap_or(ADDRESS);
    LocalModel {
        name: NAME.into(),
        program,
        folder: models.join(FOLDER),
        files: ServiceAddress::new(address).ok().map(|address| ModelFiles {
            address,
            files: FILES.into_iter().map(file).collect(),
        }),
    }
}

fn file((name, size, fingerprint): (&str, u64, &str)) -> ModelFile {
    ModelFile {
        name: name.into(),
        size,
        fingerprint: fingerprint.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_file_can_be_checked() {
        for (name, size, fingerprint) in FILES {
            assert!(size > 0, "{name}");
            assert!(
                fingerprint.len() == 64 && fingerprint.bytes().all(|one| one.is_ascii_hexdigit()),
                "{name}"
            );
            assert_eq!(fingerprint, fingerprint.to_lowercase(), "{name}");
        }
        assert!(ServiceAddress::new(ADDRESS).is_ok());
    }
}
