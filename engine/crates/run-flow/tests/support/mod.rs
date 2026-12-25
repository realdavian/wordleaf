//! The built `run-flow` tool, run as a real process so that it can really be killed, and what it leaves
//! behind.
#![allow(dead_code, clippy::unwrap_used)]

pub mod peak_memory;

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use rusqlite::Connection;

const TOOL: &str = env!("CARGO_BIN_EXE_run-flow");

/// A run that says nothing for this long has hung.
const SILENCE: Duration = Duration::from_secs(60);

pub struct Run {
    pub lines: Vec<String>,
    /// Killed before it came to its end.
    pub was_killed: bool,
    pub errors: String,
    pub peak_memory: Option<u64>,
}

impl Run {
    /// The lines that start with `word`, without it.
    pub fn said(&self, word: &str) -> Vec<&str> {
        let start = format!("{word} ");
        self.lines
            .iter()
            .filter_map(|line| line.strip_prefix(&start))
            .collect()
    }

    pub fn state(&self) -> Option<&str> {
        self.said("state").pop()
    }

    pub fn end(&self) -> String {
        let tail = &self.lines[self.lines.len().saturating_sub(5)..];
        format!("{tail:?} {}", self.errors)
    }
}

/// When to kill a run from outside. A run that waits to be killed is killed whatever this says.
#[derive(Default, Clone, Copy)]
pub struct KillWhen {
    pub lines: Option<usize>,
    pub time: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unit {
    pub step: String,
    pub key: String,
    pub state: String,
    pub digest: Option<String>,
    pub made_by: Option<String>,
    pub skip_reason: Option<String>,
}

impl Unit {
    pub fn name(&self) -> String {
        format!("{} {}", self.step, self.key)
    }
}

pub struct Tool {
    folder: tempfile::TempDir,
    pub arguments: Vec<String>,
}

impl Tool {
    pub fn new(arguments: &[&str]) -> Self {
        Self {
            folder: tempfile::tempdir().unwrap(),
            arguments: arguments.iter().map(|a| a.to_string()).collect(),
        }
    }

    pub fn data(&self) -> PathBuf {
        self.folder.path().join("data")
    }

    /// Runs it to its end, which may be its death.
    pub fn run(&self, more: &[&str]) -> Run {
        self.run_and_kill(more, KillWhen::default())
    }

    pub fn run_and_kill(&self, more: &[&str], when: KillWhen) -> Run {
        self.launch(Command::new(TOOL), more, when)
    }

    /// Runs it to its end, finding out the most memory it held.
    pub fn run_measuring_memory(&self) -> Run {
        self.launch(
            peak_memory::command(TOOL),
            &["--wait-at-end"],
            KillWhen::default(),
        )
    }

    fn launch(&self, mut command: Command, more: &[&str], when: KillWhen) -> Run {
        let started = Instant::now();
        let mut child = command
            .arg("--data")
            .arg(self.data())
            .args(&self.arguments)
            .args(more)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        let (sender, said) = mpsc::channel();
        let reading = std::thread::spawn(move || {
            for line in output.lines().map_while(Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        let mut errors = child.stderr.take().unwrap();
        let reading_errors = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = errors.read_to_string(&mut text);
            text
        });

        let mut lines: Vec<String> = Vec::new();
        let mut has_killed = false;
        let mut peak = None;
        let from_the_start = when.time.filter(|_| when.lines.is_none());
        let mut deadline = from_the_start.map(|time| started + time);
        loop {
            let patience =
                deadline.map_or(SILENCE, |at| at.saturating_duration_since(Instant::now()));
            let kill = match said.recv_timeout(patience) {
                Ok(line) => {
                    let is_the_line = when.lines == Some(lines.len() + 1);
                    if is_the_line && !has_killed {
                        deadline = when.time.map(|time| Instant::now() + time);
                    }
                    let kill = line == "waiting" || (is_the_line && when.time.is_none());
                    if line == "finished" {
                        // It waits, still running, so that the system can be asked about it.
                        peak = peak_memory::of_running(child.id());
                        drop(child.stdin.take());
                    }
                    lines.push(line);
                    kill
                }
                Err(mpsc::RecvTimeoutError::Timeout) if deadline.is_some() => true,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let _ = child.kill();
                    panic!("the tool hung after {:?}", lines.last());
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            if kill && !has_killed {
                child.kill().unwrap();
                has_killed = true;
                deadline = None;
            }
        }
        let status = child.wait().unwrap();
        reading.join().unwrap();
        let errors = reading_errors.join().unwrap();
        // It may have come to its end just before it was to be killed.
        let was_killed = has_killed && !status.success();
        let peak_memory = peak.or_else(|| peak_memory::reported(&errors));
        Run {
            lines,
            was_killed,
            errors,
            peak_memory,
        }
    }

    /// The saved database, read from a copy so that the next start meets the files as they were left. Also
    /// checks that it is undamaged and that nothing counts as done without its result.
    fn database(&self) -> Option<Connection> {
        let copy = self.folder.path().join("copy");
        let _ = std::fs::remove_dir_all(&copy);
        std::fs::create_dir_all(&copy).unwrap();
        // Not `app.db-shm`: it is only an index that SQLite builds again from the `-wal` file.
        for name in ["app.db", "app.db-wal"] {
            if self.data().join(name).exists() {
                std::fs::copy(self.data().join(name), copy.join(name)).unwrap();
            }
        }
        if !copy.join("app.db").exists() {
            return None;
        }
        let database = Connection::open(copy.join("app.db")).unwrap();
        let damage: String = database
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(damage, "ok");
        let has_units: bool = database
            .query_row(
                "SELECT COUNT(*) FROM sqlite_schema WHERE name = 'unit'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        if !has_units {
            return None;
        }
        let half_done: u32 = database
            .query_row(
                "SELECT COUNT(*) FROM unit
                 WHERE state = 'done' AND (digest IS NULL OR (result IS NULL AND file_name IS NULL))",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(half_done, 0, "units done without a result");
        Some(database)
    }

    pub fn saved(&self) -> Vec<Unit> {
        let Some(database) = self.database() else {
            return Vec::new();
        };
        let mut all = database
            .prepare(
                "SELECT step_id, key, state, digest, made_by, skip_reason FROM unit
                 ORDER BY step_id, position",
            )
            .unwrap();
        all.query_map([], |row| {
            Ok(Unit {
                step: row.get(0)?,
                key: row.get(1)?,
                state: row.get(2)?,
                digest: row.get(3)?,
                made_by: row.get(4)?,
                skip_reason: row.get(5)?,
            })
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
    }

    /// The most deaths that will stand against an unfinished unit after the next start.
    pub fn most_deaths(&self) -> u32 {
        let Some(database) = self.database() else {
            return 0;
        };
        database
            .query_row(
                "SELECT COALESCE(MAX(deaths + (only_unit AND
                     (SELECT COUNT(DISTINCT request) FROM unit WHERE state = 'running') = 1)), 0)
                 FROM unit WHERE state IN ('pending', 'running')",
                [],
                |row| row.get(0),
            )
            .unwrap()
    }

    /// The one output file of the one job, as the database names it.
    pub fn output(&self) -> String {
        let database = self.database().unwrap();
        let (job, folder, name): (String, String, String) = database
            .query_row(
                "SELECT job_id, file_folder, file_name FROM unit WHERE file_name IS NOT NULL",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .unwrap();
        let file = self
            .data()
            .join("jobs")
            .join(job)
            .join("outputs")
            .join(folder)
            .join(name);
        std::fs::read_to_string(file).unwrap()
    }

    /// Every file and folder of the data folder that nothing names. Named are the database with its log, the
    /// lock, each job's folders and copy of its source, each unit's output, and the document the tool made
    /// for itself. An empty folder for temporary files may stand there.
    pub fn unnamed_files(&self) -> Vec<PathBuf> {
        let database = self.database().unwrap();
        let always = [
            "app.db",
            "app.db-wal",
            "app.db-shm",
            "lock",
            "jobs",
            "input.txt",
        ];
        let mut named: BTreeSet<PathBuf> = always.map(PathBuf::from).into();
        let mut jobs = database.prepare("SELECT id, source_name FROM job").unwrap();
        let mut jobs = jobs.query([]).unwrap();
        while let Some(job) = jobs.next().unwrap() {
            let folder = Path::new("jobs").join(job.get::<_, String>(0).unwrap());
            let source = job.get::<_, String>(1).unwrap();
            for name in [&source, "temporary", "outputs"] {
                named.insert(folder.join(name));
            }
            named.insert(folder);
        }
        let mut outputs = database
            .prepare("SELECT job_id, file_folder, file_name FROM unit WHERE file_name IS NOT NULL")
            .unwrap();
        let mut outputs = outputs.query([]).unwrap();
        while let Some(output) = outputs.next().unwrap() {
            let text = |column| output.get::<_, String>(column).unwrap();
            let folder = Path::new("jobs")
                .join(text(0))
                .join("outputs")
                .join(text(1));
            named.insert(folder.join(text(2)));
            named.insert(folder);
        }

        let mut unnamed = Vec::new();
        let mut folders = vec![self.data()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let is_folder = path.is_dir();
                let is_empty_temporary = is_folder
                    && path.parent().is_some_and(|p| p.ends_with("temporary"))
                    && std::fs::read_dir(&path).unwrap().next().is_none();
                let name = path.strip_prefix(self.data()).unwrap();
                if !named.contains(name) && !is_empty_temporary {
                    unnamed.push(name.to_path_buf());
                }
                if is_folder {
                    folders.push(path);
                }
            }
        }
        unnamed
    }
}

/// The same numbers from the same seed, so that a failing run can be run again (SplitMix64).
pub struct SeededNumbers(pub u64);

impl SeededNumbers {
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = self.0;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        value ^ (value >> 31)
    }

    /// From `least` to `most`, both included.
    pub fn between(&mut self, least: usize, most: usize) -> usize {
        least + (self.next() % (most - least + 1) as u64) as usize
    }
}
