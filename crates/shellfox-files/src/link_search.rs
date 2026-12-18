//! Finds the file a relative terminal link names when the tab's directory alone does not.
//!
//! Tries, in order: the tab's directories, folders mentioned near the link, folders where
//! earlier links were found, the home folder, then a time-boxed search down the project. Duplicates are ranked by how many
//! of their folder names the nearby text mentions.
use crate::{CapabilityKind, FileError, FileService, Result};
pub use memory::{LinkMemory, LINK_MEMORY};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// This process's memory, for links it resolves itself.
static MEMORY: LinkMemory = LinkMemory::new();

mod evidence;
mod memory;
#[cfg(test)]
mod tests;
mod walk;

/// Nearby terminal lines a client may send, nearest first.
pub const LINK_CONTEXT_LINES: usize = 64;
pub const LINK_CONTEXT_BYTES: usize = 8 * 1024;
/// Base directories a caller may pass, such as the live and starting directories.
pub const LINK_DIRECTORIES: usize = 4;
/// Matches offered when the text does not single one out.
pub const LINK_CHOICES: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkQuery {
    /// The link as printed, without a source position.
    pub path: String,
    /// Absolute directories to try first, most relevant first.
    pub directories: Vec<String>,
    /// Folders where earlier links were found, from a caller that keeps its own
    /// [`LinkMemory`] because the resolver runs elsewhere (a WSL worker).
    #[serde(default)]
    pub remembered: Vec<String>,
    pub context: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum LinkResolution {
    Found { path: String },
    Choices { paths: Vec<String> },
    Missing,
}

impl FileService {
    /// Account-wide capabilities only: a search must not probe outside an approved root.
    pub fn resolve_link(&self, query: &LinkQuery) -> Result<LinkResolution> {
        if !matches!(
            self.capability_kind(),
            CapabilityKind::LocalDesktop | CapabilityKind::ApprovedFullAccount
        ) {
            return Err(FileError::denied());
        }
        self.authorized(false)?;
        let mut remembered = query.remembered.clone();
        remembered.extend(MEMORY.folders());
        let resolution = resolve(
            &LinkQuery {
                remembered,
                ..query.clone()
            },
            std::env::home_dir().as_deref(),
            walk::Budget::DEFAULT,
        );
        MEMORY.record(query, &resolution);
        self.authorized(false)?;
        Ok(resolution)
    }
}

/// The link split into folder names and the final name. Leading `./` and `../` are
/// kept for joining but dropped for the downward search.
struct LinkPath<'a> {
    parts: Vec<&'a str>,
    /// Index of the first part after any leading `.` or `..`.
    search_start: usize,
}

impl<'a> LinkPath<'a> {
    fn parse(raw: &'a str) -> Option<Self> {
        let parts: Vec<&str> = raw.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
        let search_start = parts
            .iter()
            .position(|part| !matches!(*part, "." | ".."))
            .unwrap_or(parts.len());
        let searchable = &parts[search_start..];
        if searchable.is_empty() || searchable.iter().any(|part| matches!(*part, "." | "..")) {
            return None;
        }
        Some(Self {
            parts,
            search_start,
        })
    }

    fn name(&self) -> &'a str {
        self.parts[self.parts.len() - 1]
    }

    /// Folder names the match must sit under, nearest last.
    fn folders(&self) -> &[&'a str] {
        &self.parts[self.search_start..self.parts.len() - 1]
    }

    fn join(&self, base: &Path) -> PathBuf {
        let mut path = base.to_path_buf();
        for part in &self.parts {
            path.push(part);
        }
        normalize(&path)
    }
}

fn resolve(query: &LinkQuery, home: Option<&Path>, budget: walk::Budget) -> LinkResolution {
    let raw = query.path.trim();
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        return home.map_or(LinkResolution::Missing, |home| found(&home.join(rest)));
    }
    if is_absolute(raw) {
        return found(Path::new(raw));
    }
    let Some(link) = LinkPath::parse(raw) else {
        return LinkResolution::Missing;
    };
    let bases: Vec<PathBuf> = query
        .directories
        .iter()
        .take(LINK_DIRECTORIES)
        .map(PathBuf::from)
        .filter(|base| base.is_absolute())
        .collect();
    for base in &bases {
        if let Some(path) = existing(&link.join(base)) {
            return LinkResolution::Found { path };
        }
    }
    let evidence = evidence::Evidence::read(&query.context);
    if let Some(path) = evidence.mentioned_folder(&link, &bases, home) {
        return LinkResolution::Found { path };
    }
    let remembered = query.remembered.iter().take(2 * LINK_MEMORY).map(Path::new);
    if let Some(path) = remembered
        .filter_map(|folder| existing(&link.join(folder)))
        .next()
    {
        return LinkResolution::Found { path };
    }
    if let Some(path) = home.and_then(|home| existing(&link.join(home))) {
        return LinkResolution::Found { path };
    }
    let roots = walk::roots(&bases, home);
    let search = walk::search(&roots, &link, home, budget);
    evidence.choose(&link, search)
}

fn found(path: &Path) -> LinkResolution {
    existing(&normalize(path)).map_or(LinkResolution::Missing, |path| LinkResolution::Found {
        path,
    })
}

fn existing(path: &Path) -> Option<String> {
    std::fs::metadata(path).ok()?;
    path.to_str().map(str::to_owned)
}

fn is_absolute(path: &str) -> bool {
    Path::new(path).is_absolute()
        || path.starts_with(['/', '\\'])
        || matches!(path.as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic())
}

/// Drops `.` and folds `..` without touching the filesystem, for display.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// Windows and macOS file names usually ignore case.
fn same_name(a: &str, b: &str) -> bool {
    if cfg!(any(windows, target_os = "macos")) {
        a.eq_ignore_ascii_case(b) || (!a.is_ascii() && a.to_lowercase() == b.to_lowercase())
    } else {
        a == b
    }
}
