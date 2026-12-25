//! Fetches the files of a model into its folder. Each is checked against its fingerprint before it gets its name, so a
//! file that has its name is whole. What was fetched stays when the work is interrupted, and the next try goes on there.

mod part;

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use network_access::{NetworkAccess, NoReply, ServiceAddress};

use crate::part::Part;

/// The disk keeps so much for everything else.
const ROOM_FOR_OTHERS: u64 = 300_000_000;

/// A server that is overloaded may ask for more, but the user is not left waiting without a word for longer.
const WAITS_AT_MOST: Duration = Duration::from_secs(30);

/// One file of a model, as it has to be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFile {
    pub name: String,
    pub size: u64,
    /// SHA-256 in small letters and digits.
    pub fingerprint: String,
}

/// The files of a model, and the address under which they are found by their names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFiles {
    pub address: ServiceAddress,
    pub files: Vec<ModelFile>,
}

/// Why the model is not here. Each is a sentence for the user.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadProblem {
    #[error("{0} cannot be reached. Check the internet connection.")]
    NotReached(String),
    #[error("The connection to {0} broke off.")]
    BrokenOff(String),
    #[error("{host} does not give the model out at the moment ({status}). Try again later.")]
    Refused { host: String, status: u16 },
    #[error("What came from {0} is not the model that this app needs. Try again later.")]
    NotTheModel(String),
    #[error("The disk is too full. The model needs {} more.", in_gigabytes(*.0))]
    NoRoom(u64),
    #[error("The model cannot be saved: {0}")]
    NotSaved(String),
}

/// How often it is tried again without the user when nothing comes.
#[derive(Debug, Clone, Copy)]
pub struct Patience {
    pub first_wait: Duration,
    /// Each wait is twice as long as the one before. Whenever something has come, it begins anew.
    pub tries: u32,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            first_wait: Duration::from_secs(1),
            tries: 6,
        }
    }
}

impl ModelFiles {
    /// In bytes, all together.
    pub fn size(&self) -> u64 {
        self.files.iter().map(|file| file.size).sum()
    }

    /// Whether every file is there.
    pub fn are_in(&self, folder: &Path) -> bool {
        self.files.iter().all(|file| file.is_in(folder))
    }

    /// How many bytes are there already.
    pub fn fetched(&self, folder: &Path) -> u64 {
        self.files.iter().map(|file| file.fetched(folder)).sum()
    }

    /// Fetches what is missing, and says each time how many bytes are there. To stop, drop what is returned: the next try
    /// goes on where this one was.
    pub async fn fetch(
        &self,
        network: &NetworkAccess,
        folder: &Path,
        patience: Patience,
        note: impl Fn(u64),
    ) -> Result<(), DownloadProblem> {
        std::fs::create_dir_all(folder).map_err(|error| not_saved(&error, 0))?;
        let missing = self.size().saturating_sub(self.fetched(folder));
        // Where the system does not say how much room there is, it shows when it runs out.
        if let Ok(room) = fs4::available_space(folder)
            && room < missing + ROOM_FOR_OTHERS
        {
            return Err(DownloadProblem::NoRoom(missing + ROOM_FOR_OTHERS - room));
        }
        for file in &self.files {
            if file.is_in(folder) {
                continue;
            }
            let others = self.fetched(folder) - file.fetched(folder);
            let fetching = Fetching {
                network,
                address: &self.address,
                file,
                patience,
            };
            fetching.fetch(folder, |here| note(others + here)).await?;
        }
        Ok(())
    }

    /// Removes everything that was fetched, also of a model that is whole.
    pub fn remove(&self, folder: &Path) -> io::Result<()> {
        for file in &self.files {
            for path in [folder.join(&file.name), file.part(folder)] {
                match std::fs::remove_file(path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

impl ModelFile {
    fn is_in(&self, folder: &Path) -> bool {
        size_of(&folder.join(&self.name)) == Some(self.size)
    }

    /// Where it is until it is whole.
    fn part(&self, folder: &Path) -> PathBuf {
        folder.join(format!("{}.part", self.name))
    }

    fn fetched(&self, folder: &Path) -> u64 {
        if self.is_in(folder) {
            self.size
        } else {
            size_of(&self.part(folder)).unwrap_or(0).min(self.size)
        }
    }
}

fn size_of(path: &Path) -> Option<u64> {
    let file = std::fs::metadata(path).ok()?;
    file.is_file().then_some(file.len())
}

struct Fetching<'a> {
    network: &'a NetworkAccess,
    address: &'a ServiceAddress,
    file: &'a ModelFile,
    patience: Patience,
}

/// How one try ended.
enum Try {
    Whole,
    /// It is worth another try, after this time if the other side has asked for one.
    Again(DownloadProblem, Option<Duration>),
}

impl Fetching<'_> {
    async fn fetch(&self, folder: &Path, note: impl Fn(u64)) -> Result<(), DownloadProblem> {
        let mut part = Part::open(self.file.part(folder)).await?;
        let mut was_wrong = false;
        loop {
            self.complete(&mut part, &note).await?;
            if part.fingerprint() == self.file.fingerprint {
                return part.finish(&folder.join(&self.file.name));
            }
            // The part from before may have been damaged on the disk, so once it is fetched anew.
            part.clear()?;
            if was_wrong {
                return Err(DownloadProblem::NotTheModel(self.host()));
            }
            was_wrong = true;
        }
    }

    /// Goes on until the part is as long as the file.
    async fn complete(&self, part: &mut Part, note: impl Fn(u64)) -> Result<(), DownloadProblem> {
        let (mut wait, mut tries) = (self.patience.first_wait, 0);
        loop {
            let before = part.size();
            let (problem, asked_for) = match self.go_on(part, &note).await? {
                Try::Whole => return Ok(()),
                Try::Again(problem, asked_for) => (problem, asked_for),
            };
            if part.size() > before {
                (wait, tries) = (self.patience.first_wait, 0);
            }
            tries += 1;
            if tries >= self.patience.tries {
                return Err(problem);
            }
            tokio::time::sleep(asked_for.unwrap_or(wait).min(WAITS_AT_MOST)).await;
            wait *= 2;
        }
    }

    /// Asks once for what is missing, and saves it as it comes.
    async fn go_on(&self, part: &mut Part, note: impl Fn(u64)) -> Result<Try, DownloadProblem> {
        let whole = self.file.size;
        if part.size() > whole {
            part.clear()?;
        }
        note(part.size());
        if part.size() == whole {
            return Ok(Try::Whole);
        }
        let asked = self
            .network
            .fetch(self.address, &self.file.name, part.size());
        let mut incoming = match asked.await {
            Ok(incoming) => incoming,
            Err(no_reply) => return Ok(Try::Again(self.sorted(no_reply), None)),
        };
        match incoming.begins_at() {
            Some(first) if first == part.size() => {}
            // It does not go on in the middle.
            Some(0) => part.clear()?,
            Some(_) => return Err(DownloadProblem::NotTheModel(self.host())),
            None => {
                let refused = DownloadProblem::Refused {
                    host: self.host(),
                    status: incoming.status(),
                };
                return match incoming.status() {
                    408 | 425 | 429 | 500..=599 => Ok(Try::Again(refused, incoming.wait())),
                    _ => Err(refused),
                };
            }
        }
        loop {
            match incoming.next().await {
                Ok(Some(piece)) => {
                    let piece = piece.as_ref();
                    if part.size() + piece.len() as u64 > whole {
                        part.clear()?;
                        return Err(DownloadProblem::NotTheModel(self.host()));
                    }
                    let missing = whole - part.size();
                    part.add(piece)
                        .map_err(|error| not_saved(&error, missing))?;
                    note(part.size());
                }
                Ok(None) if part.size() == whole => return Ok(Try::Whole),
                Ok(None) => {
                    return Ok(Try::Again(DownloadProblem::BrokenOff(self.host()), None));
                }
                Err(no_reply) => return Ok(Try::Again(self.sorted(no_reply), None)),
            }
        }
    }

    fn sorted(&self, no_reply: NoReply) -> DownloadProblem {
        match no_reply {
            NoReply::NotReached | NoReply::TooSlow => DownloadProblem::NotReached(self.host()),
            NoReply::BrokenOff => DownloadProblem::BrokenOff(self.host()),
        }
    }

    fn host(&self) -> String {
        self.address.host().into()
    }
}

fn not_saved(error: &io::Error, missing: u64) -> DownloadProblem {
    match error.kind() {
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
            DownloadProblem::NoRoom(missing)
        }
        _ => DownloadProblem::NotSaved(error.to_string()),
    }
}

/// Rounded up, since it says how much has to be made free.
fn in_gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", (bytes as f64 / 1e8).ceil() / 10.0)
}
