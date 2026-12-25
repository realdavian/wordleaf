//! `translate-file`: translates one file with a local model, with a model of your own or with a stand-in for one.

use std::error::Error;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use clap::Parser;
use clap::builder::PossibleValuesParser;
use network_access::{ServiceAddress, ServiceKey};
use storage::Observer;
use translate_file::{
    LocalModel, NotDone, OwnModel, Request, STAND_INS, Translator, announcement, lines,
    translate_file,
};
use translation::{Glossary, Service};

#[derive(Parser)]
#[command(
    name = "translate-file",
    about = "Translates a file with a local model or one of your own. Run it again to go on where it stopped."
)]
struct Arguments {
    /// The file to translate. It is never written over unless --replace says so.
    file: PathBuf,
    /// A folder, or the name of the file to write.
    #[arg(long)]
    to: PathBuf,
    /// Folder where jobs are kept.
    #[arg(long)]
    data: PathBuf,
    /// The translator that stands in for a model.
    #[arg(long, value_parser = PossibleValuesParser::new(STAND_INS), required_unless_present_any = ["model", "service"])]
    stand_in: Option<String>,
    /// Folder of the local model.
    #[arg(long, conflicts_with = "stand_in", requires_all = ["model_program", "into"])]
    model: Option<PathBuf>,
    /// The program that runs the local model.
    #[arg(long, requires = "model")]
    model_program: Option<PathBuf>,
    /// The address of a service for models, or of a program such as Ollama: https://api.deepseek.com or
    /// http://localhost:11434/v1. The text of the file is sent there.
    #[arg(long, conflicts_with_all = ["stand_in", "model"], requires_all = ["service_model", "into"])]
    service: Option<String>,
    /// The name of the model there.
    #[arg(long, requires = "service")]
    service_model: Option<String>,
    /// Read the key for the service from the standard input, so that it is in no list of commands.
    #[arg(long, requires = "service")]
    key_from_input: bool,
    /// The language of the file, such as en.
    #[arg(long, default_value = "en")]
    from: String,
    /// The language to translate into, such as zh or de.
    #[arg(long)]
    into: Option<String>,
    /// A text file with your own words for terms, one in each line: "hose = Schlauch". A line with only a term keeps
    /// it as it is. A single word with a capital letter is only found with it.
    #[arg(long)]
    glossary: Option<PathBuf>,
    /// Write over the file that --to names, if there is one.
    #[arg(long)]
    replace: bool,
    /// Requests to the translator side by side.
    #[arg(long, default_value_t = 4)]
    requests_at_once: usize,
    /// Texts in one request.
    #[arg(long, default_value_t = 1)]
    units_per_request: usize,
    /// Folder of the fonts that a PDF is written with; without it, the folder "fonts" beside this program.
    #[arg(long)]
    fonts: Option<PathBuf>,
    /// The program that reads text in pictures, for pages that come from a scanner; without it, "recognise-text"
    /// or "recognise-text-paddleocr" beside this program, if one is there.
    #[arg(long)]
    text_recogniser: Option<PathBuf>,
    /// The program that finds the paragraphs, figures and formulas on pages; without it, "find-layout-paddleocr" beside this
    /// program, if it is there.
    #[arg(long)]
    layout_finder: Option<PathBuf>,
    /// Read pages by rules alone, which takes no time but goes wrong more often.
    #[arg(long, conflicts_with = "layout_finder")]
    fast: bool,
    /// For tests: wait to be killed at the many-th named moment.
    #[arg(long, hide = true)]
    stop_at_moment: Option<usize>,
}

fn main() -> Result<ExitCode, Box<dyn Error>> {
    let arguments = Arguments::parse();
    jobs::hide_panic_messages();
    let observer = observer(arguments.stop_at_moment);
    let (from, into) = (arguments.from, arguments.into.unwrap_or_default());
    let translator =
        if let (Some(folder), Some(program)) = (arguments.model, arguments.model_program) {
            let name = folder.display().to_string();
            Translator::LocalModel(LocalModel {
                model: translation_library::LocalModel {
                    name,
                    program,
                    folder,
                    files: None,
                },
                from,
                into,
            })
        } else if let (Some(address), Some(model)) = (arguments.service, arguments.service_model) {
            match service(&address, model, arguments.key_from_input) {
                Ok(service) => Translator::Service(OwnModel {
                    service,
                    from,
                    into,
                }),
                Err(why) => {
                    println!("{why}");
                    return Ok(ExitCode::from(1));
                }
            }
        } else {
            Translator::StandIn {
                name: arguments.stand_in.unwrap_or_default(),
                from,
            }
        };
    let glossary = match arguments.glossary.as_deref().map(glossary).transpose() {
        Ok(glossary) => glossary.unwrap_or_default(),
        Err(why) => {
            println!("{why}");
            return Ok(ExitCode::from(1));
        }
    };
    let request = Request {
        file: arguments.file,
        to: arguments.to,
        data: arguments.data,
        translator,
        glossary,
        replace: arguments.replace,
        requests_at_once: arguments.requests_at_once,
        units_per_request: arguments.units_per_request,
        fonts: arguments.fonts.or_else(|| beside_this_program("fonts")),
        text_recogniser: arguments.text_recogniser.or_else(|| {
            let names = ["recognise-text", "recognise-text-paddleocr"];
            names.into_iter().find_map(program_beside_this_one)
        }),
        layout_finder: arguments
            .layout_finder
            .or_else(|| program_beside_this_one("find-layout-paddleocr"))
            .filter(|_| !arguments.fast),
    };
    if let Some(announcement) = announcement(&request) {
        println!("{announcement}");
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let code = match runtime.block_on(translate_file(&request, observer)) {
        Ok(done) => {
            if done.went_on {
                println!("Went on from the job started earlier.");
            }
            for line in lines(&done).iter().chain(&done.used) {
                println!("{line}");
            }
            done.exit_code()
        }
        Err(not_done) => {
            let (NotDone::Paused(why) | NotDone::Failed(why)) = &not_done;
            println!("{why}");
            not_done.exit_code()
        }
    };
    Ok(ExitCode::from(code))
}

fn program_beside_this_one(name: &str) -> Option<PathBuf> {
    let program = beside_this_program(&format!("{name}{}", std::env::consts::EXE_SUFFIX))?;
    program.is_file().then_some(program)
}

fn beside_this_program(name: &str) -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    Some(program.parent()?.join(name))
}

fn glossary(file: &Path) -> Result<Glossary, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|_| "The glossary cannot be read; it has to be a text file in UTF-8.")?;
    Glossary::read(&text).map_err(|problem| problem.to_string())
}

fn service(address: &str, model: String, key_from_input: bool) -> Result<Service, String> {
    let address = ServiceAddress::new(address).map_err(|problem| problem.to_string())?;
    let key = if key_from_input {
        let mut key = String::new();
        let read = std::io::stdin().read_to_string(&mut key).ok();
        let key = read.and_then(|_| ServiceKey::new(&key));
        Some(key.ok_or("What came from the standard input is not a key.")?)
    } else {
        None
    };
    Ok(Service {
        address,
        key,
        model,
    })
}

fn observer(stop_at_moment: Option<usize>) -> Observer {
    let reached = AtomicUsize::new(0);
    Arc::new(move |_| {
        if stop_at_moment == Some(reached.fetch_add(1, Ordering::Relaxed) + 1) {
            println!("waiting");
            // Nothing is ever sent: it ends when it is killed, or when the one who was to do that is gone.
            let _ = std::io::stdin().read_to_end(&mut Vec::new());
            std::process::exit(2);
        }
        Ok(())
    })
}
