use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::{DownloadProblem, not_saved};

const READ_AT_ONCE: usize = 1 << 20;

/// A file that is not whole yet, with the fingerprint of what is there.
pub(crate) struct Part {
    path: PathBuf,
    file: File,
    size: u64,
    hash: Sha256,
}

impl Part {
    /// Opens what is there from before, or begins anew.
    pub(crate) async fn open(path: PathBuf) -> Result<Self, DownloadProblem> {
        // A gigabyte takes a second to read.
        let opening = tokio::task::spawn_blocking(move || Self::read(path)).await;
        let opened = opening.map_err(|error| DownloadProblem::NotSaved(error.to_string()))?;
        opened.map_err(|error| not_saved(&error, 0))
    }

    fn read(path: PathBuf) -> io::Result<Self> {
        let mut file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        let (mut hash, mut size) = (Sha256::new(), 0);
        let mut piece = vec![0; READ_AT_ONCE];
        loop {
            match file.read(&mut piece)? {
                0 => break,
                read => {
                    hash.update(&piece[..read]);
                    size += read as u64;
                }
            }
        }
        Ok(Self {
            path,
            file,
            size,
            hash,
        })
    }

    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    pub(crate) fn add(&mut self, piece: &[u8]) -> io::Result<()> {
        self.file.write_all(piece)?;
        self.hash.update(piece);
        self.size += piece.len() as u64;
        Ok(())
    }

    pub(crate) fn clear(&mut self) -> Result<(), DownloadProblem> {
        let cleared = self.file.set_len(0);
        let cleared = cleared.and_then(|()| self.file.seek(SeekFrom::Start(0)));
        cleared.map_err(|error| not_saved(&error, 0))?;
        self.hash = Sha256::new();
        self.size = 0;
        Ok(())
    }

    pub(crate) fn fingerprint(&self) -> String {
        let hash = self.hash.clone().finalize();
        hash.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// Gives the file its name.
    pub(crate) fn finish(self, name: &Path) -> Result<(), DownloadProblem> {
        let Self { path, file, .. } = self;
        let saved = file.sync_all();
        // Windows renames no file that is open.
        drop(file);
        let named = saved.and_then(|()| std::fs::rename(path, name));
        named.map_err(|error| not_saved(&error, 0))
    }
}
