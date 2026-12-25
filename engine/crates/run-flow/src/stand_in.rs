//! Steps that stand in for reading, translating, laying out and writing a document, so that the base layer
//! can be run and killed without a model. The source file is one paragraph to a line: page, number on the
//! page and text, with tabs between.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use document_model::{
    Content, Element, ElementId, ElementKind, ElementState, Location, Page, PageBox, PageKind,
    PageSize, PageState, Place, Policy,
};
use flows::{
    DataKind, DuplicateStepType, Flow, FlowStep, IStep, SavedUnit, SettingDeclaration, SettingKind,
    StepCatalog, StepError, StepFailure, StepFuture, StepInfo, StepInput, StepResults, StepType,
    Unit,
};
use serde::{Deserialize, Serialize};

/// How much of a translation the layout step puts on its line.
const SHOWN: usize = 60;

/// Told the step and the unit before a unit is worked on.
pub(crate) type BeforeUnit = Arc<dyn Fn(&str, &str) + Send + Sync>;

#[derive(Clone)]
pub(crate) struct Behaviour {
    pub(crate) time_per_unit: Duration,
    /// Pads each translated paragraph to this size.
    pub(crate) result_bytes: usize,
    /// Requests the translating step takes side by side, one paragraph to each.
    pub(crate) requests_at_once: usize,
    pub(crate) before_unit: BeforeUnit,
}

impl Behaviour {
    fn work(&self, step: &str, unit: &str) {
        (self.before_unit)(step, unit);
        if !self.time_per_unit.is_zero() {
            std::thread::sleep(self.time_per_unit);
        }
    }
}

pub(crate) fn flow(model: &str) -> Flow {
    let mut flow = Flow::straight(
        "stand-in",
        [
            FlowStep::new("read", "read pages"),
            FlowStep::new("translate", "translate"),
            FlowStep::new("layout", "lay out"),
            FlowStep::new("write", "write file"),
        ],
    );
    set_model(&mut flow, model);
    flow
}

/// Sets the model of the translating step.
pub(crate) fn set_model(flow: &mut Flow, model: &str) {
    for step in flow.steps.iter_mut().filter(|step| step.id == "translate") {
        step.settings.insert("model".into(), model.into());
    }
}

pub(crate) fn catalog(behaviour: Behaviour) -> Result<StepCatalog, DuplicateStepType> {
    let (read, translate, layout, write) = (
        behaviour.clone(),
        behaviour.clone(),
        behaviour.clone(),
        behaviour,
    );
    StepCatalog::new([
        StepType::new(
            "read pages",
            "Read the pages",
            "Takes the text out of each page.",
            move |_| Ok(Box::new(ReadPages(read.clone())) as Box<dyn IStep>),
        )
        .takes([DataKind::SOURCE_FILE])
        .gives([DataKind::PAGES_WITH_TEXT]),
        StepType::new(
            "translate",
            "Translate",
            "Puts each paragraph into the other language.",
            move |settings| {
                let model = settings.text("model").unwrap_or_default().to_string();
                Ok(Box::new(Translate {
                    model,
                    behaviour: translate.clone(),
                }) as Box<dyn IStep>)
            },
        )
        .takes([DataKind::PAGES_WITH_TEXT])
        .gives([DataKind::TRANSLATED_TEXT])
        .settings(
            [SettingDeclaration::new("model", "Model", SettingKind::Text)
                .default_value("A")
                .can_change_for_the_rest()],
        ),
        StepType::new(
            "lay out",
            "Lay out",
            "Fits the translation onto the pages.",
            move |_| Ok(Box::new(LayOut(layout.clone())) as Box<dyn IStep>),
        )
        .takes([DataKind::PAGES_WITH_TEXT, DataKind::TRANSLATED_TEXT])
        .gives([DataKind::LAID_OUT_PAGES]),
        StepType::new(
            "write file",
            "Write the file",
            "Puts the pages into one file.",
            move |_| Ok(Box::new(WriteFile(write.clone())) as Box<dyn IStep>),
        )
        .takes([DataKind::LAID_OUT_PAGES])
        .gives([DataKind::OUTPUT_FILE]),
    ])
}

#[derive(Serialize, Deserialize)]
struct PageContent {
    page: Page,
    elements: Vec<Element>,
}

/// The elements of a page as the reading step saved them.
fn elements_of(page: &str, input: &StepInput) -> Result<Vec<Element>, StepError> {
    let content: Option<PageContent> = input.value(&DataKind::PAGES_WITH_TEXT, page)?;
    Ok(content.map(|content| content.elements).unwrap_or_default())
}

fn text_of(element: &Element) -> String {
    match &element.source {
        Some(Content::Text(text)) => text.plain_text(),
        _ => String::new(),
    }
}

/// The page, the number on the page and the text of each line of the source file.
fn paragraphs(source: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    source.lines().filter_map(|line| {
        let mut fields = line.splitn(3, '\t');
        Some((fields.next()?, fields.next()?, fields.next()?))
    })
}

fn info() -> StepInfo {
    StepInfo {
        version: "1".into(),
        ..StepInfo::default()
    }
}

struct ReadPages(Behaviour);

impl IStep for ReadPages {
    fn info(&self) -> StepInfo {
        info()
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move {
            let source = std::fs::read_to_string(&input.source_file)?;
            let mut pages: Vec<Unit> = Vec::new();
            for (page, ..) in paragraphs(&source) {
                if pages.last().is_none_or(|last| last.key != page) {
                    pages.push(Unit::new(page));
                }
            }
            Ok(pages)
        })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            let source = std::fs::read_to_string(&input.source_file)?;
            for unit in units {
                self.0.work("read", unit);
                let number: u32 = unit.parse()?;
                let mut elements = Vec::new();
                for (_, paragraph, text) in paragraphs(&source).filter(|(page, ..)| page == unit) {
                    let area = PageBox {
                        x: 0.0,
                        y: 0.0,
                        width: 1.0,
                        height: 1.0,
                    };
                    let place = Location::Page {
                        page: number,
                        paragraph: paragraph.parse()?,
                        area,
                    };
                    elements.push(Element {
                        id: ElementId(format!("{unit}.{paragraph}")),
                        kind: ElementKind::TEXT,
                        places: vec![Place::new(place)],
                        source: Some(Content::Text(text.into())),
                        policy: Policy::Translate,
                        style: None,
                        translation: None,
                        state: ElementState::Pending,
                    });
                }
                let page = Page {
                    number,
                    size: PageSize {
                        width: 595.0,
                        height: 842.0,
                    },
                    rotation: 0,
                    kind: PageKind::BornDigital,
                    state: PageState::Extracted,
                };
                results.finish_value(unit, &PageContent { page, elements })?;
            }
            Ok(())
        })
    }
}

struct Translate {
    model: String,
    behaviour: Behaviour,
}

impl IStep for Translate {
    fn info(&self) -> StepInfo {
        StepInfo {
            made_by: format!("stand-in {}", self.model),
            requests_at_once: self.behaviour.requests_at_once,
            ..info()
        }
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move {
            let mut units = Vec::new();
            // Each page is a section of its own: a request never holds paragraphs of two pages.
            for (section, page) in (0..).zip(input.unit_keys(&DataKind::PAGES_WITH_TEXT)?) {
                units.extend(elements_of(&page, input)?.into_iter().map(|element| {
                    let size = u32::try_from(text_of(&element).len()).unwrap_or(u32::MAX);
                    Unit::new(element.id.0).size(size).section(section)
                }));
            }
            Ok(units)
        })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            let mut read: Option<(&str, Vec<Element>)> = None;
            for unit in units {
                self.behaviour.work("translate", unit);
                let page = unit.split('.').next().unwrap_or_default();
                let elements = match &mut read {
                    Some((of, elements)) if *of == page => elements,
                    stale => &stale.insert((page, elements_of(page, input)?)).1,
                };
                let Some(element) = elements.iter().find(|element| element.id.0 == *unit) else {
                    let reason = "The paragraph is not there.".into();
                    results.fail(unit, StepFailure::SkipUnit { reason })?;
                    continue;
                };
                let mut translation =
                    format!("{}: {}", self.model, text_of(element).to_uppercase());
                let padding = self
                    .behaviour
                    .result_bytes
                    .saturating_sub(translation.len());
                translation.extend(std::iter::repeat_n('.', padding));
                results.finish(unit, translation)?;
            }
            Ok(())
        })
    }
}

struct LayOut(Behaviour);

impl IStep for LayOut {
    fn info(&self) -> StepInfo {
        info()
    }

    fn units<'a>(&'a self, input: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async move {
            let pages = input.unit_keys(&DataKind::PAGES_WITH_TEXT)?;
            Ok(pages.into_iter().map(Unit::new).collect())
        })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            for unit in units {
                self.0.work("layout", unit);
                let mut lines = String::new();
                for element in elements_of(unit, input)? {
                    // A skipped paragraph keeps its original.
                    let shown = match input.saved(&DataKind::TRANSLATED_TEXT, &element.id.0)? {
                        SavedUnit::Result(data) => {
                            String::from_utf8_lossy(&data[..data.len().min(SHOWN)]).into_owned()
                        }
                        _ => text_of(&element),
                    };
                    lines.push_str(&format!("{}\t{shown}\n", element.id.0));
                }
                results.finish(unit, lines)?;
            }
            Ok(())
        })
    }
}

struct WriteFile(Behaviour);

impl IStep for WriteFile {
    fn info(&self) -> StepInfo {
        info()
    }

    fn units<'a>(&'a self, _: &'a StepInput) -> StepFuture<'a, Vec<Unit>> {
        Box::pin(async { Ok(vec![Unit::new("document")]) })
    }

    fn check_service<'a>(&'a self, _: &'a StepInput) -> Option<StepFuture<'a, ()>> {
        None
    }

    fn perform<'a>(
        &'a self,
        units: &'a [String],
        input: &'a StepInput,
        results: &'a StepResults,
    ) -> StepFuture<'a, ()> {
        Box::pin(async move {
            for unit in units {
                self.0.work("write", unit);
                let file = input.temporary_folder.join("translated.txt");
                let mut output = std::fs::File::create(&file)?;
                for page in input.unit_keys(&DataKind::LAID_OUT_PAGES)? {
                    if let SavedUnit::Result(lines) =
                        input.saved(&DataKind::LAID_OUT_PAGES, &page)?
                    {
                        output.write_all(&lines)?;
                    }
                }
                drop(output);
                results.finish_file(unit, &file, "translated.txt")?;
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quiet() -> Behaviour {
        Behaviour {
            time_per_unit: Duration::ZERO,
            result_bytes: 0,
            requests_at_once: 4,
            before_unit: Arc::new(|_, _| {}),
        }
    }

    #[test]
    fn the_stand_in_flow_passes_the_flows_check() {
        let problems = flow("B").problems(&catalog(quiet()).unwrap(), false);

        assert_eq!(problems, [""; 0]);
    }

    #[test]
    fn a_line_of_the_source_file_is_a_page_a_number_and_text_that_may_hold_tabs() {
        let lines: Vec<_> = paragraphs("1\t2\tone\ttwo\nnot a paragraph\n3\t1\tthree").collect();

        assert_eq!(lines, [("1", "2", "one\ttwo"), ("3", "1", "three")]);
    }
}
