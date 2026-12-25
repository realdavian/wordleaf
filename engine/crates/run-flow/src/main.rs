//! Runs one job of stand-in steps, kept in a folder. Run it again with the same folder and it goes on. It
//! says on standard output what it does, one line at a time, and can be told to stop at a given point and
//! wait there to be killed. It is for testing the base layer.

mod stand_in;

use std::error::Error;
use std::fmt::Display;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use clap::Parser;
use flows::Flow;
use jobs::{JobEvent, JobRunner, RunOptions};
use storage::{JobId, JobStorage};

#[derive(Parser)]
#[command(
    name = "run-flow",
    about = "Runs a job of stand-in steps, to test the base layer."
)]
struct Arguments {
    /// Folder where the job is kept.
    #[arg(long)]
    data: PathBuf,
    /// Pages of the document made for a new job.
    #[arg(long, default_value_t = 3)]
    pages: u32,
    /// Paragraphs on each page.
    #[arg(long, default_value_t = 4)]
    paragraphs: u32,
    /// The translating step's model. Left out, the job keeps the one it has.
    #[arg(long)]
    model: Option<String>,
    /// Time taken by each unit.
    #[arg(long, default_value_t = 0)]
    microseconds_per_unit: u64,
    /// Size of each translated paragraph.
    #[arg(long, default_value_t = 0)]
    result_bytes: usize,
    /// Requests the translating step takes side by side, one paragraph to each.
    #[arg(long, default_value_t = 4)]
    requests_at_once: usize,
    /// Wait to be killed at the many-th named moment.
    #[arg(long)]
    stop_at_moment: Option<usize>,
    /// Wait to be killed at the first moment with this name.
    #[arg(long)]
    stop_at: Option<String>,
    /// `step:unit` before whose work to wait to be killed.
    #[arg(long)]
    stop_on: Option<String>,
    /// `step:unit` whose work panics.
    #[arg(long)]
    panic_on: Option<String>,
    /// Do not run; say what made the job's finished units.
    #[arg(long)]
    say_finished_work: bool,
    /// Do not end until standard input is closed, so that the system can be asked about the process.
    #[arg(long)]
    wait_at_end: bool,
}

/// One line, written at once, so that it has been said even if the process dies next.
fn say(line: impl Display) {
    println!("{line}");
}

fn wait_for_input_to_close() {
    // Nothing is ever sent: what matters is the end, and an error is an end too.
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
}

/// Stays where it is until it is killed. Should the one who was to do that be gone, it ends by itself.
fn wait_to_be_killed() -> ! {
    say("waiting");
    wait_for_input_to_close();
    std::process::exit(2)
}

struct StopPoints {
    at_number: Option<usize>,
    at_name: Option<String>,
    reached: AtomicUsize,
}

impl StopPoints {
    fn reached(&self, moment: &str) {
        let number = self.reached.fetch_add(1, Ordering::Relaxed) + 1;
        if self.at_number == Some(number) || self.at_name.as_deref() == Some(moment) {
            wait_to_be_killed();
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments = Arguments::parse();
    jobs::hide_panic_messages();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()?;
    runtime.block_on(run(arguments))?;
    Ok(())
}

async fn run(arguments: Arguments) -> Result<(), Box<dyn Error>> {
    let stop_points = Arc::new(StopPoints {
        at_number: arguments.stop_at_moment,
        at_name: arguments.stop_at.clone(),
        reached: AtomicUsize::new(0),
    });
    let moments = stop_points.clone();
    let observer = move |moment: &str| {
        moments.reached(moment);
        Ok(())
    };
    let storage = Arc::new(JobStorage::open_observed(
        &arguments.data,
        Arc::new(observer),
    )?);
    let (stop_on, panic_on) = (arguments.stop_on.clone(), arguments.panic_on.clone());
    let behaviour = stand_in::Behaviour {
        time_per_unit: Duration::from_micros(arguments.microseconds_per_unit),
        result_bytes: arguments.result_bytes,
        requests_at_once: arguments.requests_at_once,
        before_unit: Arc::new(move |step, unit| {
            say(format_args!("doing {step} {unit}"));
            stop_points.reached("doing");
            let here = format!("{step}:{unit}");
            if stop_on.as_ref() == Some(&here) {
                wait_to_be_killed();
            }
            assert!(panic_on.as_ref() != Some(&here), "asked to panic here");
        }),
    };
    let runner = JobRunner::new(storage.clone(), stand_in::catalog(behaviour)?);
    let job = job_of(&storage, &runner, &arguments)?;

    if arguments.say_finished_work {
        for work in runner.finished_work(&job)? {
            for share in work.shares {
                say(format_args!(
                    "made {} {} {}",
                    work.step, share.units, share.made_by
                ));
            }
        }
        return Ok(());
    }

    let marks = Arc::new(Mutex::new(Vec::new()));
    let taken = marks.clone();
    let state = runner
        .run(&job, RunOptions::default(), move |event| {
            report(&taken, event)
        })
        .await?;

    say(format_args!(
        "state {}",
        format!("{state:?}").to_lowercase()
    ));
    let kept = runner.kept_original(&job)?;
    if kept > 0 {
        say(format_args!("kept-original {kept}"));
    }
    let marks = marks.lock().unwrap_or_else(PoisonError::into_inner);
    let quarters = usual_time_of_four_units_in_each_quarter(&marks);
    say(format_args!("quarters {}", quarters.join(" ")));
    if let [first, .., last] = marks[..] {
        let each = (last - first).as_micros() / (marks.len() as u128 - 1);
        say(format_args!("microseconds per translated unit {each}"));
    }
    if arguments.wait_at_end {
        say("finished");
        wait_for_input_to_close();
    }
    Ok(())
}

/// The one job of the folder, made if it is not there.
fn job_of(
    storage: &JobStorage,
    runner: &JobRunner,
    arguments: &Arguments,
) -> Result<JobId, Box<dyn Error>> {
    if let Some(existing) = storage.jobs()?.into_iter().next() {
        if let Some(model) = &arguments.model {
            // A change is made in the saved flow, which keeps every other setting as it was.
            let mut flow = Flow::decode(&existing.flow)?;
            stand_in::set_model(&mut flow, model);
            storage.set_flow(&existing.id, &flow.encode()?)?;
        }
        return Ok(existing.id);
    }
    let source = make_source(&arguments.data, arguments.pages, arguments.paragraphs)?;
    let flow = stand_in::flow(arguments.model.as_deref().unwrap_or("A"));
    Ok(runner.create_job(&flow, &source, "en", "xx")?)
}

fn make_source(folder: &Path, pages: u32, paragraphs: u32) -> std::io::Result<PathBuf> {
    let text: String = (1..=pages.max(1))
        .flat_map(|page| (1..=paragraphs.max(1)).map(move |paragraph| (page, paragraph)))
        .map(|(page, paragraph)| {
            format!("{page}\t{paragraph}\tParagraph {paragraph} of page {page}.\n")
        })
        .collect();
    let file = folder.join("input.txt");
    std::fs::write(&file, text)?;
    Ok(file)
}

/// Says what happened, and notes when each translated unit was saved.
fn report(marks: &Mutex<Vec<Instant>>, event: JobEvent) {
    let mut marks = marks.lock().unwrap_or_else(PoisonError::into_inner);
    match event {
        JobEvent::StepStarted { step, .. } if step == "translate" => *marks = vec![Instant::now()],
        JobEvent::UnitSaved { step, unit } => {
            say(format_args!("saved {step} {unit}"));
            if step == "translate" {
                marks.push(Instant::now());
            }
        }
        JobEvent::UnitSkipped { step, unit, reason } => {
            say(format_args!("skipped {step} {unit} {reason}"));
        }
        JobEvent::Stopped {
            stop: Some(stop), ..
        } => {
            say(format_args!("stopped {}", stop.sentence()));
        }
        _ => {}
    }
}

/// The time four translated units took, in each quarter of the work, in microseconds: it would grow if the
/// work per unit did. It is the time that one such group in ten stayed under: whatever else the machine is
/// doing only ever adds time, so the fast groups say most about the work itself.
fn usual_time_of_four_units_in_each_quarter(marks: &[Instant]) -> Vec<String> {
    let fourths: Vec<Instant> = marks.iter().copied().step_by(4).collect();
    let times: Vec<u128> = fourths
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).as_micros())
        .collect();
    if times.len() < 4 {
        return Vec::new();
    }
    (0..4)
        .map(|quarter| {
            let mut part =
                times[times.len() * quarter / 4..times.len() * (quarter + 1) / 4].to_vec();
            part.sort_unstable();
            part[part.len() / 10].to_string()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_usual_time_of_four_units_is_not_moved_by_slow_ones() {
        let start = Instant::now();
        let mut at = start;
        let mut marks = vec![start];
        for group in 0..16 {
            // Every other group is held up by something else.
            let held_up = if group % 2 == 1 { 9_000 } else { 0 };
            for unit in 0..4 {
                let extra = if unit == 0 { held_up } else { 0 };
                at += Duration::from_micros(10 * (group / 4 + 1) + extra);
                marks.push(at);
            }
        }

        assert_eq!(
            usual_time_of_four_units_in_each_quarter(&marks),
            ["40", "80", "120", "160"]
        );
        assert!(usual_time_of_four_units_in_each_quarter(&marks[..12]).is_empty());
    }
}
