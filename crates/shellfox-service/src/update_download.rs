//! Resumable, verified update downloads, shared by the desktop and headless
//! updaters. Network code stays in the callers; this owns the file: bytes land
//! in `<file>.part`, a later attempt continues from its length with an HTTP
//! range, and only a file of the release's size and SHA-256 is renamed into place.
use anyhow::{Context, Result};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};

/// Why an update step failed, in words a user can act on.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    /// Lost or refused connection. The partial file is kept.
    Offline,
    DiskFull,
    Denied,
    /// The bytes did not match the release. The partial file is discarded.
    Corrupt,
}
impl Failure {
    pub fn of(error: &anyhow::Error) -> Self {
        for cause in error.chain() {
            if cause.is::<Corrupt>() {
                return Self::Corrupt;
            }
            if let Some(io) = cause.downcast_ref::<io::Error>() {
                match io.kind() {
                    io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                        return Self::DiskFull;
                    }
                    io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => {
                        return Self::Denied;
                    }
                    _ => {}
                }
            }
        }
        Self::Offline
    }
    pub fn message(self) -> &'static str {
        match self {
            Self::Offline => "The update download stopped. It continues where it left off.",
            Self::DiskFull => "Not enough disk space for the update. Free some space and retry.",
            Self::Denied => "Shellfox cannot write the update files. Check folder permissions and retry.",
            Self::Corrupt => "The download did not match the release and was discarded. Retry to download it again.",
        }
    }
}

/// The downloaded bytes are not the published release.
#[derive(Debug)]
pub struct Corrupt(pub &'static str);
impl std::fmt::Display for Corrupt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Corrupt {}

/// True when `file` already holds exactly the release bytes.
pub fn verified(file: &Path, size: u64, sha256: &str) -> Result<bool> {
    let mut source = match File::open(file) {
        Ok(source) => source,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error.into()),
    };
    let mut hash = Sha256::new();
    let copied = io::copy(&mut (&mut source).take(size + 1), &mut hash)?;
    Ok(copied == size && format!("{:x}", hash.finalize()) == sha256)
}

/// Where `name` with digest `sha256` downloads to: `<downloads>/<digest prefix>/<name>`,
/// so a partial file is only ever continued with the same release bytes.
/// Every other download is removed.
pub fn slot(downloads: &Path, name: &str, sha256: &str) -> Result<PathBuf> {
    let id = sha256.get(..16).context("Invalid release digest")?;
    anyhow::ensure!(
        !name.is_empty() && Path::new(name).file_name() == Some(name.as_ref()),
        "Invalid release asset name"
    );
    fs::create_dir_all(downloads.join(id))?;
    for entry in fs::read_dir(downloads)?.flatten() {
        if entry.file_name() != id {
            let path = entry.path();
            // remove_dir_all does not follow a symlink; it removes the link.
            let _ = match entry.file_type() {
                Ok(kind) if kind.is_dir() => fs::remove_dir_all(path),
                _ => fs::remove_file(path),
            };
        }
    }
    Ok(downloads.join(id).join(name))
}

fn part_path(destination: &Path) -> PathBuf {
    let mut name = destination.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

pub struct Partial {
    destination: PathBuf,
    part: PathBuf,
    file: File,
    hash: Sha256,
    received: u64,
    size: u64,
    sha256: String,
}
impl Partial {
    /// Opens or continues `<destination>.part`.
    pub fn open(destination: &Path, size: u64, sha256: &str) -> Result<Self> {
        let part = part_path(destination);
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&part)
            .with_context(|| format!("Could not save the update to {}", part.display()))?;
        let mut hash = Sha256::new();
        let mut received = file.metadata()?.len();
        if received > size {
            file.set_len(0)?;
            received = 0;
        } else {
            io::copy(&mut (&mut file).take(received), &mut hash)?;
        }
        file.seek(io::SeekFrom::Start(received))?;
        Ok(Self {
            destination: destination.to_owned(),
            part,
            file,
            hash,
            received,
            size,
            sha256: sha256.to_owned(),
        })
    }
    pub fn received(&self) -> u64 {
        self.received
    }
    /// The `Range` header for the request, when bytes are already saved.
    pub fn range(&self) -> Option<String> {
        (self.received > 0).then(|| format!("bytes={}-", self.received))
    }
    /// Checks the response status against the requested range. A server that
    /// ignores the range sends the whole file, so the partial file restarts.
    pub fn accept(&mut self, status: u16, content_range: Option<&str>) -> Result<()> {
        let expected = format!(
            "bytes {}-{}/{}",
            self.received,
            self.size.saturating_sub(1),
            self.size
        );
        match status {
            200 => self.restart(),
            206 if self.received > 0 && content_range == Some(expected.as_str()) => Ok(()),
            _ => {
                if status == 206 || status == 416 {
                    self.restart()?;
                }
                anyhow::bail!("Release download failed with HTTP {status}")
            }
        }
    }
    fn restart(&mut self) -> Result<()> {
        self.file.set_len(0)?;
        self.file.seek(io::SeekFrom::Start(0))?;
        self.hash = Sha256::new();
        self.received = 0;
        Ok(())
    }
    pub fn write(&mut self, chunk: &[u8]) -> Result<()> {
        self.received += chunk.len() as u64;
        if self.received > self.size {
            self.discard();
            return Err(Corrupt("The download is larger than the release").into());
        }
        self.hash.update(chunk);
        self.file.write_all(chunk)?;
        Ok(())
    }
    /// Verifies and moves the file into place. A short file stays for the next
    /// attempt; a wrong digest is deleted.
    pub fn finish(mut self) -> Result<PathBuf> {
        self.file.sync_all()?;
        anyhow::ensure!(
            self.received == self.size,
            "The download ended early ({} of {} bytes)",
            self.received,
            self.size
        );
        if format!("{:x}", self.hash.clone().finalize()) != self.sha256 {
            self.discard();
            return Err(Corrupt("Release checksum verification failed").into());
        }
        drop(self.file);
        fs::rename(&self.part, &self.destination)?;
        Ok(self.destination)
    }
    fn discard(&mut self) {
        let _ = self.file.set_len(0);
        let _ = fs::remove_file(&self.part);
    }
}

#[cfg(test)]
#[path = "update_download_tests.rs"]
mod tests;
