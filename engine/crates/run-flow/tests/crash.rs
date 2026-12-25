//! Kills a real process that runs a job, again and again, and checks what it finds afterwards. These
//! are the only tests that wait for real.
#![allow(clippy::unwrap_used)]

mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::time::Duration;

use support::{KillWhen, Run, SeededNumbers, Tool, Unit};

/// 60 pages of 6 paragraphs: 481 units in four steps.
const DOCUMENT: [&str; 6] = [
    "--pages",
    "60",
    "--paragraphs",
    "6",
    "--microseconds-per-unit",
    "2000",
];

/// The places where the tool can be told to stop.
const MOMENTS: [&str; 7] = [
    "writing",
    "recovering",
    "recovered",
    "units started",
    "saving unit",
    "unit saved",
    "doing",
];

/// Watches over the kills of one job: what was saved stays saved, and is never done a second time.
struct Watch<'a> {
    tool: &'a Tool,
    done: BTreeMap<String, Unit>,
    kills: usize,
}

impl<'a> Watch<'a> {
    fn new(tool: &'a Tool) -> Self {
        Self {
            tool,
            done: BTreeMap::new(),
            kills: 0,
        }
    }

    fn done_in(&self, step: &str) -> BTreeSet<String> {
        let units = self.done.values().filter(|unit| unit.step == step);
        units.map(|unit| unit.key.clone()).collect()
    }

    fn look(&mut self, run: &Run, how: &str) {
        let kills = self.kills;
        let redone: Vec<&str> = run
            .said("doing")
            .into_iter()
            .filter(|name| self.done.contains_key(*name))
            .collect();
        assert!(
            redone.is_empty(),
            "done again after {kills} kills, {how}: {redone:?}"
        );
        let now: BTreeMap<String, Unit> = self
            .tool
            .saved()
            .into_iter()
            .filter(|unit| unit.state == "done")
            .map(|unit| (unit.name(), unit))
            .collect();
        for (name, unit) in &self.done {
            let kept = now.get(name);
            assert_eq!(
                kept,
                Some(unit),
                "saved work lost after {kills} kills, {how}"
            );
        }
        for name in run.said("saved") {
            assert!(
                now.contains_key(name),
                "reported saved but is not, {how}: {name}"
            );
        }
        self.done = now;
    }

    /// Runs the tool expecting it to be killed.
    fn kill(&mut self, how: &str, more: &[&str], when: KillWhen) {
        let run = self.tool.run_and_kill(more, when);
        assert!(run.was_killed, "not killed, {how}: {}", run.end());
        self.kills += 1;
        self.look(&run, how);
    }

    fn kill_at(&mut self, moment: &str, more: &[&str]) {
        let more = [more, &["--stop-at", moment]].concat();
        self.kill(&format!("at {moment}"), &more, KillWhen::default());
    }

    /// One kill of a random sort, after about `pace` more units. With a pace of 0 it comes before any unit
    /// is touched.
    ///
    /// A third death of one unit while it ran alone would have it skipped, rightly, and the result would no
    /// longer be that of an undisturbed run. So once a unit has two, the kill comes between units.
    fn kill_somehow(&mut self, more: &[&str], pace: usize, numbers: &mut SeededNumbers) {
        if pace == 0 {
            let moment = ["opening", "recovering", "recovered"][numbers.between(0, 2)];
            return self.kill_at(moment, more);
        }
        if self.tool.most_deaths() >= 2 {
            return self.kill_at("unit saved", more);
        }
        match numbers.between(0, 3) {
            0 => {
                // Seven named moments go by for each unit, so this comes within the next `pace` of them.
                let number = numbers.between(1, 7 * pace).to_string();
                let more = [more, &["--stop-at-moment", &number]].concat();
                self.kill(&format!("at moment {number}"), &more, KillWhen::default());
            }
            1 => self.kill_at(MOMENTS[numbers.between(0, MOMENTS.len() - 1)], more),
            2 => {
                // Two lines are said for each unit.
                let lines = numbers.between(1, 4 * pace);
                let when = KillWhen {
                    lines: Some(lines),
                    ..KillWhen::default()
                };
                self.kill(&format!("after {lines} lines"), more, when);
            }
            _ => {
                // At any instant, and yet no further on where the computer is slow.
                let lines = numbers.between(1, 4 * pace);
                let time = Duration::from_micros(numbers.between(0, 4_000) as u64);
                let when = KillWhen {
                    lines: Some(lines),
                    time: Some(time),
                };
                self.kill(&format!("{time:?} after {lines} lines"), more, when);
            }
        }
    }

    fn finish(&mut self, more: &[&str]) {
        let run = self.tool.run(more);
        assert_eq!(run.state(), Some("done"), "{}", run.end());
        self.look(&run, "at the end");
    }
}

#[test]
fn a_job_killed_at_fifty_moments_ends_with_the_same_result_and_no_work_done_twice() {
    let undisturbed = Tool::new(&DOCUMENT);
    let disturbed = Tool::new(&DOCUMENT);
    let whole = undisturbed.run(&[]);
    assert_eq!(whole.state(), Some("done"), "{}", whole.end());
    let mut numbers = SeededNumbers(20_261_224);
    let mut watch = Watch::new(&disturbed);

    // While the folder is new: at the very start, in each migration and while the source file is copied.
    for moment in [
        "opening",
        "migrating 1",
        "migrating 2",
        "writing source copy",
    ] {
        watch.kill_at(moment, &[]);
    }
    let right_after_start = KillWhen {
        time: Some(Duration::ZERO),
        ..KillWhen::default()
    };
    watch.kill("right after start", &[], right_after_start);
    while watch.kills < 47 {
        // Spread over the job. Many kills come before any unit is done, so the others are paced further.
        // A run does at most about two and a half times its pace and a few more, and the cap keeps that too
        // few to finish the job.
        let left = 470_usize.saturating_sub(watch.done.len());
        watch.kill_somehow(
            &[],
            (2 * left / (47 - watch.kills)).min(left / 3),
            &mut numbers,
        );
    }
    let translated = watch.done_in("translate").len();
    assert!(translated > 250, "only {translated} by then");
    watch.kill(
        "while a page is laid out",
        &["--stop-on", "layout:58"],
        KillWhen::default(),
    );
    watch.kill_at("writing output file", &[]);
    watch.kill_at("output file renamed", &[]);
    watch.finish(&[]);

    assert_eq!(watch.kills, 50);
    let expected = undisturbed.saved();
    assert_eq!(expected.len(), 481);
    assert_eq!(disturbed.saved(), expected);
    assert_eq!(disturbed.output(), undisturbed.output());
    assert_eq!(disturbed.unnamed_files(), [] as [PathBuf; 0]);
    println!(
        "50 kills: all {} units as in an undisturbed run",
        expected.len()
    );
}

#[test]
fn a_model_changed_half_way_through_killed_runs_keeps_what_the_first_one_made() {
    let tool = Tool::new(&[
        "--pages",
        "24",
        "--paragraphs",
        "6",
        "--microseconds-per-unit",
        "2000",
    ]);
    let mut numbers = SeededNumbers(7);
    let mut watch = Watch::new(&tool);
    while watch.done_in("translate").len() < 60 {
        watch.kill_somehow(&[], 4, &mut numbers);
    }
    let by_first = watch.done_in("translate");
    assert!(by_first.len() < 144);

    for _ in 0..5 {
        watch.kill_somehow(&["--model", "B"], 4, &mut numbers);
    }
    watch.finish(&["--model", "B"]);

    let translated: Vec<Unit> = tool
        .saved()
        .into_iter()
        .filter(|unit| unit.step == "translate")
        .collect();
    assert_eq!(translated.len(), 144);
    for unit in &translated {
        let model = if by_first.contains(&unit.key) {
            "A"
        } else {
            "B"
        };
        assert_eq!(
            unit.made_by,
            Some(format!("stand-in {model}")),
            "{}",
            unit.key
        );
    }
    assert_eq!(tool.unnamed_files(), [] as [PathBuf; 0]);
    let output = tool.output();
    assert_eq!(output.lines().count(), 144);
    for line in output.lines() {
        let (key, text) = line.split_once('\t').unwrap();
        let model = if by_first.contains(key) { "A: " } else { "B: " };
        assert!(text.starts_with(model), "{line}");
    }
    // What a window would ask before continuing.
    let asked = tool.run(&["--say-finished-work"]);
    let mut said = asked.said("made");
    said.sort_unstable();
    let mut shares = [
        format!("translate {} stand-in A", by_first.len()),
        format!("translate {} stand-in B", 144 - by_first.len()),
    ];
    // Which comes first depends on where in the document the first one's units stand.
    shares.sort();
    assert_eq!(said, shares);
}

#[test]
fn a_unit_that_ends_the_app_every_time_is_skipped_and_the_job_goes_on() {
    let tool = Tool::new(&[
        "--pages",
        "3",
        "--paragraphs",
        "4",
        "--stop-on",
        "translate:2.3",
    ]);
    let mut deaths = 0;
    let mut last = tool.run(&[]);
    while last.was_killed && deaths < 10 {
        deaths += 1;
        last = tool.run(&[]);
    }

    // Once among others, which counts against no one, then three times alone.
    assert_eq!(deaths, 4);
    assert_eq!(last.state(), Some("done"), "{}", last.end());
    let saved = tool.saved();
    let skipped: Vec<&Unit> = saved
        .iter()
        .filter(|unit| unit.state == "skipped")
        .collect();
    assert_eq!(
        skipped.iter().map(|u| u.name()).collect::<Vec<_>>(),
        ["translate 2.3"]
    );
    let reason = "The app stopped 3 times while working on it.";
    assert_eq!(skipped[0].skip_reason.as_deref(), Some(reason));
    assert_eq!(
        saved.iter().filter(|unit| unit.state == "done").count(),
        3 + 11 + 3 + 1
    );
    assert!(tool.output().contains("2.3\tParagraph 3 of page 2."));
}

#[test]
fn a_unit_whose_work_panics_is_skipped_without_the_app_stopping() {
    let tool = Tool::new(&[
        "--pages",
        "3",
        "--paragraphs",
        "4",
        "--panic-on",
        "translate:2.3",
    ]);

    let run = tool.run(&[]);

    assert_eq!(run.state(), Some("done"), "{}", run.end());
    let reason = "It failed 4 times. Something unexpected went wrong here (panic).";
    assert_eq!(run.said("skipped"), [format!("translate 2.3 {reason}")]);
    assert_eq!(run.said("kept-original"), ["1"]);
    assert!(tool.output().contains("2.3\tParagraph 3 of page 2."));
    // A panic is told by its place alone, as what it says may hold text of the document.
    assert!(run.errors.contains("panic at "), "{}", run.errors);
    assert!(run.errors.contains("main.rs:"), "{}", run.errors);
    assert!(
        !run.errors.contains("asked to panic here"),
        "{}",
        run.errors
    );
}
