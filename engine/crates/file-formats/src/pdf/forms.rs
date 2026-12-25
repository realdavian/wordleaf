//! Pages within pages. Some programs put all that a page shows into a form, a drawing of its own that the page
//! shows with one instruction. Its instructions are taken into the page, so that it is read and changed as any
//! other. A smaller form is a figure and stays as it is.

use hayro_interpret::kurbo::{Affine, Rect, Shape as _};
use lopdf::content::Operation;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream};

use super::instructions::{instructions, written};
use super::page_attribute;
use crate::FileProblem;

/// How much of the page a form covers that is more than a figure on it.
const MOST_OF_THE_PAGE: f64 = 0.7;

/// How many forms within one another are looked into. A damaged file may have one that shows itself.
const DEEPEST: usize = 5;

/// The groups of resources whose names instructions use.
const GROUPS: [&str; 7] = [
    "Font",
    "XObject",
    "ExtGState",
    "ColorSpace",
    "Pattern",
    "Shading",
    "Properties",
];

/// Whether anything was changed.
pub(super) fn take_in_forms(document: &mut Document) -> Result<bool, FileProblem> {
    let mut is_changed = false;
    for page in document.get_pages().into_values() {
        let area = page_area(document, page);
        let own = page_attribute(document, page, b"Resources");
        let own = own
            .and_then(|own| own.as_dict().ok())
            .cloned()
            .unwrap_or_default();
        if !shows_forms(document, &own) {
            continue;
        }
        let mut taking = Taking {
            document,
            page_area: area,
            resources: own.clone(),
            taken: 0,
        };
        let content = instructions(&document.get_page_content(page))?;
        let content = taking.with_forms(content, &own, State::default(), 0);
        let (resources, taken) = (taking.resources, taking.taken);
        if taken == 0 {
            continue;
        }
        is_changed = true;
        let content = document.add_object(Stream::new(Dictionary::new(), written(content)?));
        let page = document
            .get_dictionary_mut(page)
            .map_err(|_| FileProblem::DamagedPdf)?;
        page.set("Contents", Object::Reference(content));
        page.set("Resources", Object::Dictionary(resources));
    }
    Ok(is_changed)
}

fn shows_forms(document: &Document, resources: &Dictionary) -> bool {
    let shown = resources
        .get_deref(b"XObject", document)
        .and_then(Object::as_dict);
    shown.is_ok_and(|shown| {
        shown.iter().any(|(_, object)| {
            let object = document
                .dereference(object)
                .ok()
                .and_then(|(_, object)| object.as_stream().ok());
            object.is_some_and(is_form)
        })
    })
}

fn is_form(stream: &Stream) -> bool {
    stream
        .dict
        .get(b"Subtype")
        .and_then(Object::as_name)
        .is_ok_and(|name| name == b"Form")
}

/// In the file's own coordinates.
fn page_area(document: &Document, page: ObjectId) -> f64 {
    let area = [&b"CropBox"[..], b"MediaBox"]
        .into_iter()
        .find_map(|name| four_numbers(document, page_attribute(document, page, name)?));
    area.map_or(612.0 * 792.0, |area| area.area())
}

fn numbers<const N: usize>(document: &Document, object: &Object) -> Option<[f64; N]> {
    let list = object.as_array().ok()?;
    let numbers: Option<Vec<f64>> = list
        .iter()
        .map(|number| {
            document
                .dereference(number)
                .ok()?
                .1
                .as_float()
                .ok()
                .map(f64::from)
        })
        .collect();
    numbers?.try_into().ok()
}

fn four_numbers(document: &Document, object: &Object) -> Option<Rect> {
    let [x0, y0, x1, y1] = numbers(document, object)?;
    Some(Rect::new(x0, y0, x1, y1).abs())
}

/// What decides how a form is shown.
#[derive(Debug, Clone, Copy)]
struct State {
    transform: Affine,
    is_see_through: bool,
    is_blended: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            transform: Affine::IDENTITY,
            is_see_through: false,
            is_blended: false,
        }
    }
}

impl State {
    fn set(&mut self, document: &Document, settings: &Dictionary) {
        for name in [&b"ca"[..], b"CA"] {
            if let Ok(share) = settings
                .get_deref(name, document)
                .and_then(Object::as_float)
            {
                self.is_see_through = share < 1.0;
            }
        }
        if let Ok(mode) = settings.get_deref(b"BM", document) {
            self.is_blended = !matches!(mode.as_name(), Ok(b"Normal" | b"Compatible"));
        }
    }
}

struct Taking<'a> {
    document: &'a Document,
    page_area: f64,
    /// Those of the page, with those of each form that is taken in.
    resources: Dictionary,
    taken: usize,
}

impl Taking<'_> {
    /// The instructions with those of each form that is as large as the page in the place of the one that
    /// shows it. `own` are the resources that their names stand for.
    fn with_forms(
        &mut self,
        instructions: Vec<Operation>,
        own: &Dictionary,
        mut state: State,
        depth: usize,
    ) -> Vec<Operation> {
        let mut result = Vec::with_capacity(instructions.len());
        let mut saved = Vec::new();
        for instruction in instructions {
            match instruction.operator.as_str() {
                "q" => saved.push(state),
                "Q" => state = saved.pop().unwrap_or(state),
                "cm" => {
                    let transform =
                        numbers(self.document, &Object::Array(instruction.operands.clone()));
                    state.transform *= transform.map_or(Affine::IDENTITY, Affine::new);
                }
                "gs" => {
                    if let Some(settings) = self.named(own, "ExtGState", &instruction)
                        && let Ok(settings) = settings.as_dict()
                    {
                        state.set(self.document, settings);
                    }
                }
                "Do" if depth < DEEPEST => {
                    if let Some(form) = self.form(own, &instruction, state, depth) {
                        result.extend(form);
                        continue;
                    }
                }
                _ => {}
            }
            result.push(instruction);
        }
        result
    }

    fn named(&self, own: &Dictionary, group: &str, instruction: &Operation) -> Option<Object> {
        let name = instruction.operands.first()?.as_name().ok()?;
        let group = own
            .get_deref(group.as_bytes(), self.document)
            .ok()?
            .as_dict()
            .ok()?;
        group.get_deref(name, self.document).ok().cloned()
    }

    /// The instructions of a form, if it is taken in.
    fn form(
        &mut self,
        own: &Dictionary,
        shows: &Operation,
        state: State,
        depth: usize,
    ) -> Option<Vec<Operation>> {
        let form = self.named(own, "XObject", shows)?;
        let form = form.as_stream().ok().filter(|form| is_form(form))?;
        let entry = |name: &[u8]| form.dict.get_deref(name, self.document).ok();
        // What can be hidden as a whole, or is seen through as a whole, has to stay one thing. A mask is no
        // hindrance: it cuts the same off from each part as from the whole.
        if entry(b"OC").is_some() || state.is_see_through || state.is_blended {
            return None;
        }
        let matrix = entry(b"Matrix").and_then(|matrix| numbers(self.document, matrix));
        let matrix = matrix.map_or(Affine::IDENTITY, Affine::new);
        let transform = state.transform * matrix;
        let bounds = four_numbers(self.document, entry(b"BBox")?)?;
        if (transform * bounds.to_path(0.1)).bounding_box().area()
            < MOST_OF_THE_PAGE * self.page_area
        {
            return None;
        }
        let of_form = entry(b"Resources")
            .and_then(|own| own.as_dict().ok())
            .cloned();
        // A pattern begins where the form does.
        let has_patterns = of_form.as_ref().is_some_and(|own| own.has(b"Pattern"));
        if has_patterns && transform != Affine::IDENTITY {
            return None;
        }
        let content = instructions(&form.get_plain_content().ok()?).ok()?;
        let open = still_open(&content)?;

        self.taken += 1;
        let begin = format!("Form{}", self.taken);
        let content: Vec<Operation> = match &of_form {
            Some(of_form) => {
                self.add(of_form, &begin);
                let is_known = |group: &str, name: &[u8]| {
                    let group = of_form.get_deref(group.as_bytes(), self.document);
                    group
                        .and_then(Object::as_dict)
                        .is_ok_and(|group| group.has(name))
                };
                let renamed = content
                    .into_iter()
                    .map(|instruction| renamed(instruction, &begin, is_known))
                    .collect();
                let now = self.resources.clone();
                let state = State { transform, ..state };
                self.with_forms(renamed, &now, state, depth + 1)
            }
            None => self.with_forms(content, own, State { transform, ..state }, depth + 1),
        };
        let plain = |name: &str| Operation::new(name, Vec::new());
        let list = |values: &[f64]| values.iter().map(|&value| Object::Real(value)).collect();
        let mut result = vec![plain("q")];
        if matrix != Affine::IDENTITY {
            result.push(Operation::new("cm", list(&matrix.as_coeffs())));
        }
        let corner = [bounds.x0, bounds.y0, bounds.width(), bounds.height()];
        result.push(Operation::new("re", list(&corner)));
        result.extend([plain("W"), plain("n")]);
        result.extend(content);
        result.extend((0..=open).map(|_| plain("Q")));
        Some(result)
    }

    /// Adds the resources of a form to those of the page, each under a name of its own.
    fn add(&mut self, of_form: &Dictionary, begin: &str) {
        for group in GROUPS {
            let group = group.as_bytes();
            let Ok(more) = of_form
                .get_deref(group, self.document)
                .and_then(Object::as_dict)
            else {
                continue;
            };
            let all = self
                .resources
                .get_deref(group, self.document)
                .and_then(Object::as_dict);
            let mut all = all.cloned().unwrap_or_default();
            for (name, object) in more {
                all.set(new_name(begin, name), object.clone());
            }
            self.resources.set(group, Object::Dictionary(all));
        }
    }
}

fn new_name(begin: &str, name: &[u8]) -> Vec<u8> {
    [begin.as_bytes(), name].concat()
}

/// The instruction with the new name of what it uses.
fn renamed(
    mut instruction: Operation,
    begin: &str,
    is_known: impl Fn(&str, &[u8]) -> bool,
) -> Operation {
    let (group, at) = match instruction.operator.as_str() {
        "Tf" => ("Font", 0),
        "Do" => ("XObject", 0),
        "gs" => ("ExtGState", 0),
        "cs" | "CS" => ("ColorSpace", 0),
        "scn" | "SCN" => ("Pattern", instruction.operands.len().saturating_sub(1)),
        "sh" => ("Shading", 0),
        "BDC" | "DP" => ("Properties", 1),
        _ => return instruction,
    };
    match instruction.operands.get_mut(at) {
        Some(Object::Name(name)) if is_known(group, name) => *name = new_name(begin, name),
        // The numbers by which a reading program finds its way are those of the form, not of the page.
        Some(Object::Dictionary(properties)) => {
            properties.remove(b"MCID");
        }
        _ => {}
    }
    instruction
}

/// How many saved states are left at the end, or nothing if more are taken back than were saved.
fn still_open(instructions: &[Operation]) -> Option<usize> {
    instructions.iter().try_fold(0_usize, |open, instruction| {
        match instruction.operator.as_str() {
            "q" => Some(open + 1),
            "Q" => open.checked_sub(1),
            _ => Some(open),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use lopdf::dictionary;

    /// A file with one page that shows a form of this size, which shows a word in the font `F1`.
    fn file(width: i64, settings: Dictionary) -> (Document, ObjectId) {
        let mut document = Document::with_version("1.7");
        let form = dictionary! {
            "Type" => "XObject", "Subtype" => "Form", "BBox" => vec![0.into(), 0.into(), width.into(), 100.into()],
            "Resources" => dictionary! { "Font" => dictionary! { "F1" => dictionary! { "BaseFont" => "Inner" } } },
        };
        let content = b"q /P <</MCID 3>> BDC BT /F1 10 Tf (Hello) Tj ET EMC".to_vec();
        let form = document.add_object(Stream::new(form, content));
        let content =
            document.add_object(Stream::new(dictionary! {}, b"q /G gs /X1 Do Q".to_vec()));
        let pages = document.new_object_id();
        let page = document.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages, "Contents" => content,
            "Resources" => dictionary! {
                "XObject" => dictionary! { "X1" => form }, "ExtGState" => dictionary! { "G" => settings },
                "Font" => dictionary! { "F1" => dictionary! { "BaseFont" => "Outer" } },
            },
        });
        document.set_object(
            pages,
            dictionary! {
                "Type" => "Pages", "Kids" => vec![page.into()], "Count" => 1,
                "MediaBox" => vec![0.into(), 0.into(), 100.into(), 100.into()],
            },
        );
        let catalog = document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
        document.trailer.set("Root", catalog);
        (document, page)
    }

    fn names(document: &Document, page: ObjectId) -> Vec<String> {
        let content = instructions(&document.get_page_content(page)).unwrap();
        content
            .into_iter()
            .map(|instruction| instruction.operator)
            .collect()
    }

    #[test]
    fn a_form_as_large_as_the_page_becomes_part_of_it() {
        let (mut document, page) = file(100, dictionary! { "ca" => 1 });
        assert!(take_in_forms(&mut document).unwrap());
        let expected = [
            "q", "gs", "q", "re", "W", "n", "q", "BDC", "BT", "Tf", "Tj", "ET", "EMC", "Q", "Q",
            "Q",
        ];
        assert_eq!(names(&document, page), expected);
        let content = instructions(&document.get_page_content(page)).unwrap();
        assert_eq!(content[9].operands[0].as_name().unwrap(), b"Form1F1");
        assert!(!content[7].operands[1].as_dict().unwrap().has(b"MCID"));
        let fonts = document.get_page_fonts(page).unwrap();
        let font = |name: &[u8]| {
            fonts[name]
                .get(b"BaseFont")
                .unwrap()
                .as_name()
                .unwrap()
                .to_vec()
        };
        assert_eq!(
            (font(b"F1"), font(b"Form1F1")),
            (b"Outer".to_vec(), b"Inner".to_vec())
        );
    }

    #[test]
    fn a_figure_stays_a_form() {
        let (mut document, page) = file(60, dictionary! {});
        assert!(!take_in_forms(&mut document).unwrap());
        assert_eq!(names(&document, page), ["q", "gs", "Do", "Q"]);
    }

    #[test]
    fn what_is_seen_through_as_a_whole_stays_a_form() {
        let (mut document, _) = file(100, dictionary! { "ca" => 0.5 });
        assert!(!take_in_forms(&mut document).unwrap());
    }

    #[test]
    fn a_form_that_shows_itself_ends() {
        let (mut document, page) = file(100, dictionary! {});
        let form = document.get_page_resources(page).unwrap().0.unwrap();
        let form = form
            .get(b"XObject")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"X1")
            .unwrap()
            .as_reference()
            .unwrap();
        let stream = document
            .get_object_mut(form)
            .unwrap()
            .as_stream_mut()
            .unwrap();
        stream.dict.set(
            "Resources",
            dictionary! { "XObject" => dictionary! { "X1" => form } },
        );
        stream.set_plain_content(b"/X1 Do".to_vec());
        assert!(take_in_forms(&mut document).unwrap());
        assert_eq!(
            names(&document, page)
                .iter()
                .filter(|name| *name == "Do")
                .count(),
            1
        );
    }
}
