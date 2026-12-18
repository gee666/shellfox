//! Folders where earlier links were found. Repeating a link, or naming another file
//! in the same output folder, then resolves without a search.
use super::{is_absolute, LinkPath, LinkQuery, LinkResolution};
use std::{path::Path, sync::Mutex};

/// Most recent first.
pub const LINK_MEMORY: usize = 32;

#[derive(Default)]
pub struct LinkMemory(Mutex<Vec<String>>);

impl LinkMemory {
    pub const fn new() -> Self {
        Self(Mutex::new(Vec::new()))
    }

    pub fn folders(&self) -> Vec<String> {
        self.0
            .lock()
            .map(|folders| folders.clone())
            .unwrap_or_default()
    }

    /// Keeps the found file's folder and, for `deep/a.png`, the folder that holds
    /// `deep`. The tab's own directories are tried anyway and are not kept. An
    /// absolute query is a match the user picked, so only its folder is kept.
    pub fn record(&self, query: &LinkQuery, resolution: &LinkResolution) {
        let LinkResolution::Found { path } = resolution else {
            return;
        };
        let raw = query.path.trim();
        let depth = if is_absolute(raw) {
            1
        } else {
            match LinkPath::parse(raw) {
                Some(link) => link.parts.len() - link.search_start,
                None => return,
            }
        };
        let found = Path::new(path);
        let mut folders: Vec<String> = [found.ancestors().nth(1), found.ancestors().nth(depth)]
            .into_iter()
            .flatten()
            .filter_map(|folder| folder.to_str().map(str::to_owned))
            .filter(|folder| !query.directories.contains(folder))
            .collect();
        folders.dedup();
        let Ok(mut kept) = self.0.lock() else {
            return;
        };
        kept.retain(|folder| !folders.contains(folder));
        folders.append(&mut kept);
        folders.truncate(LINK_MEMORY);
        *kept = folders;
    }
}
