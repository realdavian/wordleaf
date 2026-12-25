//! Files that cannot be translated: each gets one sentence that says what is wrong and what to do.

mod support;

use std::path::Path;

use file_formats::{
    FileProblem, IDocumentReader, IDocumentWriter, LARGEST_FILE_BYTES, LARGEST_NUMBER_OF_PIECES,
    MarkdownReader, MarkdownWriter, Translations, WritingSettings, file_types, load_file,
    recognise,
};
use support::small_powerpoint_files::powerpoint_file;
use support::small_word_files::{paragraph, run, word_file};

fn read(content: &[u8]) -> Result<usize, FileProblem> {
    MarkdownReader.read(content).map(|elements| elements.len())
}

#[test]
fn content_that_cannot_be_read_says_why() {
    let picture = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00";

    assert_eq!(read(b""), Err(FileProblem::Empty));
    assert_eq!(read(picture), Err(FileProblem::NotText));
    assert_eq!(read(b"Caf\xe9 \xfcber"), Err(FileProblem::UnknownEncoding));
    for wordless in [
        &b"  \n\n"[..],
        b"```\ncode\n```\n",
        b"42 | 7\n",
        b"<p><code>x</code></p>\n",
    ] {
        assert_eq!(
            read(wordless),
            Err(FileProblem::NothingToTranslate),
            "{wordless:?}"
        );
    }
}

#[test]
fn utf_8_with_or_without_a_mark_and_utf_16_with_one_are_read() {
    let utf16: Vec<u8> = "\u{feff}# Héllo\n"
        .encode_utf16()
        .flat_map(u16::to_be_bytes)
        .collect();

    for content in [
        &b"# H\xc3\xa9llo\n"[..],
        b"\xef\xbb\xbf# H\xc3\xa9llo\n",
        &utf16,
    ] {
        assert_eq!(read(content), Ok(1), "{content:?}");
    }
}

#[test]
fn a_file_is_recognised_by_its_ending_and_its_content() {
    let name_of = |name: &str, content: &[u8]| {
        recognise(Path::new(name), content).map(|file_type| file_type.name)
    };

    for name in ["README.md", "a folder/NOTES.MARKDOWN", "x.mkd"] {
        assert_eq!(name_of(name, b"text"), Ok("Markdown"), "{name}");
    }
    for name in ["notes.txt", "picture.png", "README", ".md", "x.md.bak"] {
        assert_eq!(
            name_of(name, b"text"),
            Err(FileProblem::UnknownType),
            "{name}"
        );
    }
    assert_eq!(
        name_of("photo.md", b"\xff\xd8\xff\xe0\x00\x10JFIF\x00"),
        Err(FileProblem::NotText)
    );
    assert_eq!(name_of("empty.md", b""), Err(FileProblem::Empty));
}

#[test]
fn every_listed_type_can_be_asked_for_by_its_endings() {
    for file_type in file_types() {
        let content = match file_type.name {
            "PDF" => b"%PDF-1.7".to_vec(),
            "Word" => word_file(&paragraph(&run("Text")), &[]),
            "PowerPoint" => powerpoint_file(&[], &[]),
            _ => b"text".to_vec(),
        };
        for ending in file_type.endings {
            let found = recognise(Path::new(&format!("file.{ending}")), &content);
            assert_eq!(found.map(|found| found.name), Ok(file_type.name));
        }
    }
}

#[test]
fn a_file_that_is_gone_or_is_a_folder_or_is_too_large_says_so() {
    let folder = tempfile::tempdir().unwrap();
    let large = folder.path().join("large.md");
    std::fs::File::create(&large)
        .unwrap()
        .set_len(LARGEST_FILE_BYTES + 1)
        .unwrap();
    let good = folder.path().join("good.md");
    std::fs::write(&good, "text").unwrap();

    assert_eq!(load_file(&good), Ok(b"text".to_vec()));
    assert_eq!(
        load_file(&folder.path().join("gone.md")),
        Err(FileProblem::Missing)
    );
    assert_eq!(load_file(folder.path()), Err(FileProblem::Folder));
    assert_eq!(
        load_file(&large),
        Err(FileProblem::TooLarge {
            megabytes: LARGEST_FILE_BYTES / (1024 * 1024)
        })
    );
}

#[test]
fn a_file_of_too_many_small_pieces_is_refused_before_it_takes_much_memory() {
    let fits = "a\n\n".repeat(LARGEST_NUMBER_OF_PIECES);
    let too_many = "a\n\n".repeat(LARGEST_NUMBER_OF_PIECES + 1);

    assert_eq!(read(fits.as_bytes()), Ok(LARGEST_NUMBER_OF_PIECES));
    assert_eq!(read(too_many.as_bytes()), Err(FileProblem::TooManyPieces));
    assert_eq!(
        MarkdownWriter.write(
            too_many.as_bytes(),
            Vec::new(),
            &Translations::new(),
            &WritingSettings::default()
        ),
        Err(FileProblem::TooManyPieces)
    );
}

#[cfg(unix)]
#[test]
fn a_file_that_may_not_be_read_says_so() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let locked = folder.path().join("locked.md");
    std::fs::write(&locked, "text").unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    // The administrator may read it all the same.
    if std::fs::read(&locked).is_err() {
        assert_eq!(load_file(&locked), Err(FileProblem::NotAllowed));
    }
}

#[test]
fn every_problem_is_one_sentence_that_ends_with_what_to_do() {
    let problems = [
        FileProblem::Missing,
        FileProblem::NotAllowed,
        FileProblem::Folder,
        FileProblem::Unreadable,
        FileProblem::TooLarge { megabytes: 8 },
        FileProblem::UnknownType,
        FileProblem::Empty,
        FileProblem::NotText,
        FileProblem::UnknownEncoding,
        FileProblem::NothingToTranslate,
        FileProblem::TranslationsDoNotFit,
    ];
    for problem in problems {
        let sentence = problem.to_string();
        assert!(sentence.ends_with('.'), "{sentence}");
        assert!(!sentence.contains(". "), "{sentence}");
        assert!(
            sentence.contains(';') || sentence.contains(", so "),
            "{sentence}"
        );
    }
}
