//! What a text file is made of. UTF-8 with or without a byte order mark and UTF-16 with one are read, and a
//! file is written the way it was read. Anything else is refused: a guess could change letters unnoticed.

use crate::FileProblem;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoding {
    Utf8,
    Utf8WithMark,
    Utf16LittleEndian,
    Utf16BigEndian,
}

/// The text of a file, without its byte order mark, and how it was written.
pub(crate) fn decode(content: &[u8]) -> Result<(String, Encoding), FileProblem> {
    let (text, encoding) = match content {
        [0xef, 0xbb, 0xbf, rest @ ..] => (utf8(rest)?, Encoding::Utf8WithMark),
        // UTF-32, whose mark begins like that of UTF-16.
        [0xff, 0xfe, 0, 0, ..] | [0, 0, 0xfe, 0xff, ..] => {
            return Err(FileProblem::UnknownEncoding);
        }
        [0xff, 0xfe, rest @ ..] => (
            utf16(rest, u16::from_le_bytes)?,
            Encoding::Utf16LittleEndian,
        ),
        [0xfe, 0xff, rest @ ..] => (utf16(rest, u16::from_be_bytes)?, Encoding::Utf16BigEndian),
        _ if content.starts_with(b"%PDF-") || content.contains(&0) => {
            return Err(FileProblem::NotText);
        }
        _ => (utf8(content)?, Encoding::Utf8),
    };
    match () {
        () if text.is_empty() => Err(FileProblem::Empty),
        () if text.contains('\0') => Err(FileProblem::NotText),
        () => Ok((text, encoding)),
    }
}

fn utf8(content: &[u8]) -> Result<String, FileProblem> {
    String::from_utf8(content.to_vec()).map_err(|_| FileProblem::UnknownEncoding)
}

fn utf16(content: &[u8], unit: fn([u8; 2]) -> u16) -> Result<String, FileProblem> {
    let (pairs, rest) = content.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(FileProblem::UnknownEncoding);
    }
    char::decode_utf16(pairs.iter().map(|pair| unit(*pair)))
        .collect::<Result<_, _>>()
        .map_err(|_| FileProblem::UnknownEncoding)
}

impl Encoding {
    pub(crate) fn encode(self, text: &str) -> Vec<u8> {
        let units = std::iter::once(0xfeff).chain(text.encode_utf16());
        match self {
            Self::Utf8 => text.into(),
            Self::Utf8WithMark => ["\u{feff}".as_bytes(), text.as_bytes()].concat(),
            Self::Utf16LittleEndian => units.flat_map(u16::to_le_bytes).collect(),
            Self::Utf16BigEndian => units.flat_map(u16::to_be_bytes).collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str, order: fn(u16) -> [u8; 2]) -> Vec<u8> {
        std::iter::once(0xfeff)
            .chain(text.encode_utf16())
            .flat_map(order)
            .collect()
    }

    #[test]
    fn each_accepted_encoding_is_read_and_written_back_the_same() {
        let files = [
            ("Ünï 水 😀".as_bytes().to_vec(), Encoding::Utf8),
            (b"\xef\xbb\xbfone".to_vec(), Encoding::Utf8WithMark),
            (
                utf16("水 😀", u16::to_le_bytes),
                Encoding::Utf16LittleEndian,
            ),
            (utf16("水 😀", u16::to_be_bytes), Encoding::Utf16BigEndian),
        ];
        for (content, encoding) in files {
            let decoded = decode(&content);
            assert_eq!(decoded.as_ref().map(|(_, found)| *found), Ok(encoding));
            let text = decoded.map(|(text, _)| text).unwrap_or_default();
            assert!(!text.starts_with('\u{feff}'));
            assert_eq!(encoding.encode(&text), content);
        }
    }

    #[test]
    fn what_cannot_be_read_safely_is_refused_with_the_reason() {
        let cases: [(&[u8], FileProblem); 9] = [
            (b"", FileProblem::Empty),
            (b"\xef\xbb\xbf", FileProblem::Empty),
            (b"caf\xe9", FileProblem::UnknownEncoding),
            (
                b"\xff\xfe\x00\x00a\x00\x00\x00",
                FileProblem::UnknownEncoding,
            ),
            (b"\xff\xfea", FileProblem::UnknownEncoding),
            (b"\xff\xfe\x00\xd8", FileProblem::UnknownEncoding),
            (b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR", FileProblem::NotText),
            (b"a\x00b\x00", FileProblem::NotText),
            (b"%PDF-1.7\nplain so far", FileProblem::NotText),
        ];
        for (content, problem) in cases {
            assert_eq!(decode(content).map(|_| ()), Err(problem), "{content:?}");
        }
    }
}
