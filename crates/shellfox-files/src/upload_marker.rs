//! The record Shellfox writes beside each finished upload. It survives restarts, so the
//! retention clock starts when the upload was saved, not at a file time another program can
//! change (access time) or the file system may lack (creation time).
use crate::{private, transfer_contracts::uuid_serde, ErrorCode, Result};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsStr,
    fs::File,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

/// Starts with a dot, which `sanitize_upload_name` strips, so no upload can take this name.
pub(crate) const MARKER_NAME: &str = ".shellfox-upload";
const MARKER_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UploadMarker {
    pub version: u8,
    #[serde(with = "uuid_serde")]
    pub upload_id: Uuid,
    pub file_name: String,
    /// The terminal tab the upload was sent to.
    #[serde(with = "uuid_serde")]
    pub tab_id: Uuid,
    pub saved_ms: u64,
}
impl UploadMarker {
    pub fn new(upload_id: Uuid, file_name: &str, tab_id: Uuid, saved: SystemTime) -> Self {
        Self {
            version: 1,
            upload_id,
            file_name: file_name.to_owned(),
            tab_id,
            saved_ms: saved
                .duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as u64),
        }
    }
    pub fn saved(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(self.saved_ms)
    }
    /// `directory` is the upload's own private directory.
    pub fn write(&self, directory: &File) -> Result<()> {
        let bytes = serde_json::to_vec(self).map_err(|_| crate::FileError::conflict())?;
        private::write(directory, OsStr::new(MARKER_NAME), &bytes, None).map(|_| ())
    }
    /// `None` when there is no marker. A marker that is not private, not ours or not
    /// version 1 is an error.
    pub fn read(directory: &File) -> Result<Option<Self>> {
        let read = match private::read(directory, OsStr::new(MARKER_NAME), MARKER_BYTES) {
            Ok(read) => read,
            Err(error) if error.code == ErrorCode::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        match serde_json::from_slice::<Self>(&read.bytes) {
            Ok(marker) if marker.version == 1 => Ok(Some(marker)),
            _ => Err(crate::FileError::denied()),
        }
    }
}
