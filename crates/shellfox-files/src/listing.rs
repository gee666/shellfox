//! Folder listings: read whole, put in a fixed order, then cut into bounded pages.
use crate::{
    paths, service, EntryKind, FileEntry, FileList, FileService, Location, Result, LIST_BYTES,
    LIST_LIMIT, LIST_MAX,
};
use std::path::Path;

impl FileService {
    /// The first page of a folder.
    pub fn list(&self, input: &Location) -> Result<FileList> {
        self.list_page(input, 0)
    }

    /// One reply's worth of entries after the first `offset`, folders first.
    pub fn list_page(&self, input: &Location, offset: usize) -> Result<FileList> {
        self.list_range(input, offset, LIST_LIMIT, LIST_BYTES)
    }

    /// As much of a folder as a client shows, for callers without a reply size limit.
    pub fn list_all(&self, input: &Location) -> Result<FileList> {
        self.list_range(input, 0, LIST_MAX, usize::MAX)
    }

    fn list_range(
        &self,
        input: &Location,
        offset: usize,
        limit: usize,
        max_bytes: usize,
    ) -> Result<FileList> {
        let (dir, path) = self.directory(&input.path)?;
        let mut found = Vec::new();
        for entry in dir.entries()? {
            let entry = entry?;
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if paths::validate(&name).is_ok() {
                // The type comes with the directory read; full metadata waits for the page.
                let file = !entry.file_type()?.is_dir();
                found.push((file, name.to_lowercase(), name, entry));
            }
        }
        found.sort_unstable_by(|a, b| (a.0, &a.1, &a.2).cmp(&(b.0, &b.1, &b.2)));
        let total = found.len();
        let mut listing = FileList {
            path: paths::display(&path)?,
            parent_path: self.listing_parent(&path)?,
            entries: Vec::new(),
            truncated: false,
        };
        let mut bytes =
            128 + json_bytes(&listing.path) + listing.parent_path.as_deref().map_or(0, json_bytes);
        let mut next = offset;
        for (_, _, name, entry) in found.into_iter().skip(offset) {
            let full_path = paths::display(&path.join(&name))?;
            let cost = json_bytes(&full_path) + json_bytes(&name) + 64;
            if listing.entries.len() >= limit || bytes + cost > max_bytes {
                break;
            }
            // An entry deleted since the directory was read keeps its place, so that
            // the next page's offset stays right.
            let kind = entry
                .metadata()
                .map_or(EntryKind::Other, |metadata| service::kind(&metadata));
            listing.entries.push(FileEntry {
                name,
                path: full_path,
                kind,
            });
            bytes += cost;
            next += 1;
        }
        listing.truncated = next < total;
        self.authorized(false)?;
        Ok(listing)
    }

    fn listing_parent(&self, path: &Path) -> Result<Option<String>> {
        let private = self.is_private_scope();
        if self.root_path().is_some_and(|root| root == path) || private && path == Path::new(".") {
            return Ok(None);
        }
        path.parent()
            .map(|parent| {
                if private && parent.as_os_str().is_empty() {
                    Ok(".".to_owned())
                } else {
                    paths::display(parent)
                }
            })
            .transpose()
    }
}

/// Bytes `text` takes inside a JSON string. Listed names have no control characters.
fn json_bytes(text: &str) -> usize {
    text.len() + text.matches(['"', '\\']).count()
}

impl FileList {
    /// Where the next page starts, or `None` when the folder is complete or at the client's
    /// limit. A page that adds nothing ends the listing rather than repeating the request.
    pub fn next_offset(&self) -> Option<usize> {
        (self.truncated && !self.entries.is_empty() && self.entries.len() < LIST_MAX)
            .then_some(self.entries.len())
    }

    /// Adds the page read at `next_offset`. Returns whether it brought any entries.
    pub fn append(&mut self, page: FileList) -> bool {
        let grew = !page.entries.is_empty();
        self.truncated = page.truncated;
        self.entries.extend(page.entries);
        if self.entries.len() > LIST_MAX {
            self.entries.truncate(LIST_MAX);
            self.truncated = true;
        }
        grew
    }

    /// The path of a file in this folder, in the host's own separator style.
    pub fn child_path(&self, name: &str) -> String {
        let separator = if self.path.contains('\\') { '\\' } else { '/' };
        let folder = self.path.trim_end_matches(['/', '\\']);
        format!("{folder}{separator}{name}")
    }
}
