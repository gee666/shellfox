//! Adopts uploads left by an earlier run, so they expire like this run's own.
//!
//! Only an entry shaped like one Shellfox writes is touched: a UUID-named private directory
//! with one uploaded file, its marker, or the stage of an interrupted upload. Anything else in
//! the inbox, such as a link or a file the user added, is left alone and never blocks it.
//!
//! One accepted limit: a file someone creates, say through the file explorer, as the only
//! file in a new UUID-named folder of the inbox looks exactly like a 0.10.0-beta.5/6 upload,
//! which has no marker, and expires by its modification time.
use crate::{
    content, paths,
    upload_inbox::SavedUpload,
    upload_marker::{UploadMarker, MARKER_NAME},
    *,
};
use cap_std::fs::Dir;
use std::{path::Path, time::SystemTime};
use uuid::Uuid;

/// More entries than an upload directory ever holds.
const ENTRY_LIMIT: usize = 4;

enum Leftover {
    Saved(Box<SavedUpload>),
    /// An interrupted upload or a half-deleted one: these files go, then the directory.
    Abandoned(Vec<String>),
    Foreign,
}

impl UploadInbox {
    pub(crate) fn restore(&mut self) -> Result<()> {
        self.verify_root()?;
        let (base, relative, _) = self.capability.base(".")?;
        let root = paths::descend(base, &relative)?;
        let Ok(entries) = root.entries() else {
            return Ok(());
        };
        let ids: Vec<_> = entries
            .filter_map(|entry| {
                let name = entry.ok()?.file_name().into_string().ok()?;
                Uuid::parse_str(&name)
                    .ok()
                    .filter(|id| id.to_string() == name)
            })
            .collect();
        for id in ids {
            match classify(&root, id) {
                Ok(Leftover::Saved(saved)) => {
                    self.saved.insert(id, *saved);
                }
                Ok(Leftover::Abandoned(names)) => {
                    let removed = names
                        .iter()
                        .try_for_each(|name| self.remove_upload_file(id, name));
                    if removed.is_ok() {
                        let _ = self.remove_empty_directory(id);
                    }
                }
                Ok(Leftover::Foreign) | Err(_) => {}
            }
        }
        Ok(())
    }
}

fn is_stage(name: &str) -> bool {
    name.strip_prefix(".shellfox-transfer-")
        .and_then(|rest| rest.strip_suffix(".partial"))
        .is_some_and(|id| Uuid::parse_str(id).is_ok())
}

/// Errors, such as a link where the directory should be, also leave the entry alone.
fn classify(root: &Dir, id: Uuid) -> Result<Leftover> {
    let name = id.to_string();
    let info = root.symlink_metadata(&name)?;
    paths::reject_link(&info)?;
    if !info.is_dir() {
        return Ok(Leftover::Foreign);
    }
    let directory = paths::descend(root.try_clone()?, Path::new(&name))?;
    let mut upload = None;
    let mut marker = false;
    let mut stages = Vec::new();
    for (index, entry) in directory.entries()?.enumerate() {
        let entry = entry?;
        let info = entry.metadata()?;
        let Ok(name) = entry.file_name().into_string() else {
            return Ok(Leftover::Foreign);
        };
        if index >= ENTRY_LIMIT || paths::reject_link(&info).is_err() || !info.is_file() {
            return Ok(Leftover::Foreign);
        }
        if name == MARKER_NAME {
            marker = true;
        } else if is_stage(&name) {
            stages.push(name);
        } else if upload.replace(name).is_some() {
            return Ok(Leftover::Foreign);
        }
    }
    let record = if marker {
        match UploadMarker::read(&directory.try_clone()?.into_std_file())? {
            Some(record)
                if record.upload_id == id
                    && upload.as_ref().is_none_or(|file| *file == record.file_name) =>
            {
                Some(record)
            }
            _ => return Ok(Leftover::Foreign),
        }
    } else {
        None
    };
    let Some(file_name) = upload else {
        if marker {
            stages.push(MARKER_NAME.to_owned());
        }
        return Ok(Leftover::Abandoned(stages));
    };
    if !stages.is_empty() || sanitize_upload_name(&file_name) != file_name {
        return Ok(Leftover::Foreign);
    }
    let file = content::open_regular(&directory, Path::new(&file_name))?;
    let metadata = file.metadata()?;
    let now = SystemTime::now();
    let saved = match &record {
        Some(record) => record.saved(),
        None => metadata.modified()?.into_std(),
    };
    Ok(Leftover::Saved(Box::new(SavedUpload {
        relative: format!("{id}/{file_name}"),
        size: metadata.len(),
        // A clock set back must not keep an upload forever.
        saved: saved.min(now),
        tab: record.as_ref().map(|record| record.tab_id),
        identity: HandleIdentity::from_cap_file(&file)?,
        marker,
        completion: None,
    })))
}
