//! PDF files: those with real text, and those whose pages are pictures once their words have been recognised.

mod actual_text;
mod blocks;
mod covering;
mod drawing;
mod erasing;
mod fitting;
mod fonts;
mod forms;
mod ink;
mod instructions;
mod layout;
mod left_out;
mod lines;
mod links;
mod page_content;
mod picture;
mod recognised;
mod right_to_left;
mod tables;
mod texts;
mod typesetting;
mod words;
mod writer;

use hayro_interpret::InterpreterCache;
use hayro_interpret::hayro_syntax::page::Page;
use hayro_interpret::hayro_syntax::{LoadPdfError, Pdf};
use lopdf::{Document, Object, ObjectId};

use document_model::Element;

use crate::{FileProblem, IDocumentReader, IPagePictures, PageFindings};
use blocks::{Block, blocks};
use fonts::page_fonts;
use forms::take_in_forms;
use ink::Ink;
use instructions::instructions;
pub use layout::{FoundPart, LayoutKind, PageLayout, PageLayouts};
use left_out::{is_a_picture, left_out};
use links::{Link, links};
use page_content::{PageContent, page_content};
pub use picture::PagePicture;
pub use recognised::{FoundLine, FoundWord, LineOnPage, RecognisedPage, RecognisedPages};
use recognised::{have_serifs, slant};
use texts::{element, texts};
pub use writer::PdfWriter;

/// The file as the reader of pages needs it and as it is changed.
struct OpenPdf {
    pages: Pdf,
    document: Document,
}

/// The file with every form that holds a whole page taken into that page.
fn open(content: &[u8]) -> Result<OpenPdf, FileProblem> {
    let mut pdf = open_as_it_is(content)?;
    if take_in_forms(&mut pdf.document)? {
        let mut changed = Vec::new();
        let saved = pdf.document.save_to(&mut changed);
        saved.map_err(|_| FileProblem::DamagedPdf)?;
        pdf.pages = pages_of(changed)?;
    }
    Ok(pdf)
}

fn open_as_it_is(content: &[u8]) -> Result<OpenPdf, FileProblem> {
    let pages = pages_of(content.to_vec())?;
    let document = Document::load_mem(content).map_err(|_| FileProblem::DamagedPdf)?;
    Ok(OpenPdf { pages, document })
}

fn pages_of(content: Vec<u8>) -> Result<Pdf, FileProblem> {
    Pdf::new(content).map_err(|problem| match problem {
        LoadPdfError::Decryption(_) => FileProblem::PasswordNeeded,
        LoadPdfError::Invalid => FileProblem::DamagedPdf,
    })
}

/// What the file says of a page, or of the group of pages it belongs to.
fn page_attribute<'a>(document: &'a Document, page: ObjectId, name: &[u8]) -> Option<&'a Object> {
    let mut id = Some(page);
    // A damaged file may have a group that belongs to itself.
    for _ in 0..50 {
        let node = document.get_dictionary(id?).ok()?;
        if let Ok(own) = node.get_deref(name, document) {
            return Some(own);
        }
        id = node.get(b"Parent").and_then(Object::as_reference).ok();
    }
    None
}

/// A page as it was read.
struct ReadPage {
    content: PageContent,
    blocks: Vec<Block>,
    links: Vec<Link>,
    /// What was read in it, if it is a picture.
    recognised: Option<RecognisedPage>,
    layout: Option<PageLayout>,
}

/// A block that a text, or a part of one, stands in.
#[derive(Debug, Clone)]
struct Part {
    page: usize,
    block: usize,
    /// How many letters at its start stay where they are, such as the sign of a list item.
    skipped_letters: usize,
}

fn read_pages(pdf: &OpenPdf, findings: &PageFindings) -> Result<Vec<ReadPage>, FileProblem> {
    let mut numbers = 1..;
    let have_serifs = have_serifs(&findings.recognised);
    each_page(pdf, |mut content, id| {
        let number = numbers.next().unwrap_or(u32::MAX);
        let recognised = findings.recognised.get(&number);
        let layout = findings.layouts.get(&number);
        if let Some(recognised) = recognised {
            recognised.take_into(&mut content, have_serifs);
        }
        ReadPage {
            blocks: blocks(&content, layout),
            links: links(&pdf.document, id, content.to_page),
            recognised: recognised.cloned(),
            layout: layout.cloned(),
            content,
        }
    })
}

/// What `made_of` makes of each page.
fn each_page<Made>(
    pdf: &OpenPdf,
    mut made_of: impl FnMut(PageContent, ObjectId) -> Made,
) -> Result<Vec<Made>, FileProblem> {
    let ids = pdf.document.get_pages();
    let pages = pdf.pages.pages();
    if ids.len() != pages.len() {
        return Err(if pdf.document.trailer.has(b"Encrypt") {
            FileProblem::PasswordNeeded
        } else {
            FileProblem::DamagedPdf
        });
    }
    let cache = InterpreterCache::new();
    pages
        .iter()
        .zip(ids.into_values())
        .map(|(page, id)| {
            let own = instructions(&pdf.document.get_page_content(id))?;
            let fonts = page_fonts(&pdf.document, id, &own);
            let content = page_content(page, &own, fonts, pdf.pages.xref(), &cache)?;
            Ok(made_of(content, id))
        })
        .collect()
}

/// Reads PDF files with real text.
pub struct PdfReader;

impl IDocumentReader for PdfReader {
    fn recognise(&self, content: &[u8]) -> Result<(), FileProblem> {
        // Some programs write a few bytes of their own before it.
        let start = &content[..content.len().min(1024)];
        if start.windows(5).any(|bytes| bytes == b"%PDF-") {
            Ok(())
        } else {
            Err(FileProblem::DamagedPdf)
        }
    }

    fn read(&self, content: &[u8]) -> Result<Vec<Element>, FileProblem> {
        self.read_with(content, &PageFindings::default())
    }

    fn read_with(
        &self,
        content: &[u8],
        findings: &PageFindings,
    ) -> Result<Vec<Element>, FileProblem> {
        let pages = read_pages(&open(content)?, findings)?;
        let texts = texts(&pages);
        if texts.is_empty() {
            let is_unread =
                |page: &ReadPage| page.recognised.is_none() && is_a_picture(&page.content);
            return Err(if pages.iter().any(is_unread) {
                FileProblem::ScannedPdf
            } else {
                FileProblem::NothingToTranslate
            });
        }
        let left_out = left_out(&pages).into_iter().map(|left| left.element);
        let texts = texts.iter().map(|text| element(text, &pages));
        Ok(texts.chain(left_out).collect())
    }

    fn pages(&self, content: &[u8]) -> Result<Option<u32>, FileProblem> {
        let pages = pages_of(content.to_vec())?.pages().len();
        Ok(u32::try_from(pages).ok())
    }

    fn version(&self) -> u32 {
        3
    }
}

impl IPagePictures for PdfReader {
    fn number_of_pages(&self, content: &[u8]) -> Result<u32, FileProblem> {
        let pages = pages_of(content.to_vec())?.pages().len();
        u32::try_from(pages).map_err(|_| FileProblem::DamagedPdf)
    }

    fn pages_to_recognise(&self, content: &[u8]) -> Result<Vec<u32>, FileProblem> {
        let is_a_picture = each_page(&open(content)?, |page, _| is_a_picture(&page))?;
        let pages = (1..).zip(is_a_picture);
        Ok(pages
            .filter(|(_, is_it)| *is_it)
            .map(|(page, _)| page)
            .collect())
    }

    fn picture(&self, content: &[u8], page: u32) -> Result<PagePicture, FileProblem> {
        with_page(content, page, |page| {
            let as_it_is = PagePicture::of_page(page, PagePicture::TO_READ, 0.0)?;
            match slant(&Ink::of(&as_it_is)) {
                0.0 => Ok(as_it_is),
                by => PagePicture::of_page(page, PagePicture::TO_READ, by),
            }
        })
    }

    fn small_picture(
        &self,
        content: &[u8],
        page: u32,
        is_a_picture: bool,
    ) -> Result<PagePicture, FileProblem> {
        with_page(content, page, |page| {
            let by = if is_a_picture {
                slant(&Ink::of(&PagePicture::of_page(
                    page,
                    PagePicture::TO_READ,
                    0.0,
                )?))
            } else {
                0.0
            };
            PagePicture::of_page(page, PagePicture::SMALL, by)
        })
    }
}

/// What `made_of` makes of the page with this number, from 1.
fn with_page<Made>(
    content: &[u8],
    page: u32,
    made_of: impl for<'a> FnOnce(&'a Page<'a>) -> Result<Made, FileProblem>,
) -> Result<Made, FileProblem> {
    let pdf = pages_of(content.to_vec())?;
    let page = usize::try_from(page)
        .ok()
        .and_then(|page| page.checked_sub(1));
    let page = page.and_then(|page| pdf.pages().get(page));
    made_of(page.ok_or(FileProblem::DamagedPdf)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes what is found on each page of the files in `PDFS`, one path in each line, to the folder `INTO`,
    /// so that it can be drawn over the page and looked at.
    #[test]
    #[ignore = "looks at files of your own"]
    fn what_is_found_in_files() {
        let (Ok(files), Ok(into)) = (std::env::var("PDFS"), std::env::var("INTO")) else {
            return;
        };
        for file in files.lines().filter(|file| !file.is_empty()) {
            let name = std::path::Path::new(file).file_stem().unwrap();
            let start = std::time::Instant::now();
            let pages = open(&std::fs::read(file).unwrap())
                .and_then(|pdf| read_pages(&pdf, &PageFindings::default()));
            let pages = match pages {
                Ok(pages) => pages,
                Err(problem) => {
                    println!("{name:?}: {problem}");
                    continue;
                }
            };
            println!("{name:?}: {} pages in {:?}", pages.len(), start.elapsed());
            let mut fonts: Vec<String> = pages
                .iter()
                .flat_map(|page| &page.content.fonts)
                .map(|font| format!("{font:?}"))
                .collect();
            fonts.sort();
            fonts.dedup();
            std::fs::write(
                std::path::Path::new(&into).join(format!("{}.fonts", name.display())),
                fonts.join("\n"),
            )
            .unwrap();
            let words: Vec<String> = texts(&pages)
                .iter()
                .map(|text| {
                    let mut shown = String::new();
                    for piece in text.words.text.pieces() {
                        match piece {
                            document_model::Piece::Text(text) => shown += text,
                            document_model::Piece::Start(mark) => {
                                shown += &format!("‹{}:{}|", mark.number, mark.kind.name())
                            }
                            document_model::Piece::End(number) => shown += &format!("|{number}›"),
                            document_model::Piece::Single(mark) => {
                                shown += &format!("«{}:{}»", mark.kind.name(), mark.shows())
                            }
                        }
                    }
                    let named: Vec<&str> = text
                        .words
                        .named_links
                        .iter()
                        .map(|link| link.says.as_str())
                        .collect();
                    format!(
                        "{}\t{}\t{:?}\t{}\t{shown}\t{named:?}",
                        text.id.0,
                        text.kind.name(),
                        text.policy,
                        text.parts.len()
                    )
                })
                .collect();
            std::fs::write(
                std::path::Path::new(&into).join(format!("{}.txt", name.display())),
                words.join("\n"),
            )
            .unwrap();
            let mut out = String::new();
            for (number, page) in pages.iter().enumerate() {
                for block in &page.blocks {
                    let lines: Vec<String> = block
                        .lines
                        .iter()
                        .map(|line| line.text(&page.content))
                        .collect();
                    let area = block.area;
                    out += &format!(
                        "{number}\t{:?}\t{:.1}\t{:.1}\t{:.1}\t{:.1}\t{}\n",
                        block.kind,
                        area.x0,
                        area.y0,
                        area.x1,
                        area.y1,
                        lines.join(" ⏎ ")
                    );
                }
            }
            let file = std::path::Path::new(&into).join(format!("{}.tsv", name.display()));
            std::fs::write(file, out).unwrap();
        }
    }
}
