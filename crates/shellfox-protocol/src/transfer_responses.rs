use crate::{validation::ensure, *};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FileReadKind {
    Text,
    Image,
    Binary,
}
/// Raster types a viewer may preview. SVG is excluded: it is text, previewed
/// through a renderer that cannot read local or network resources.
pub const PREVIEW_IMAGE_MIME_TYPES: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/gif",
    "image/webp",
    "image/x-icon",
    "image/avif",
];
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileReadTransfer {
    #[serde(deserialize_with = "crate::ids::wire_id")]
    pub transfer_id: TransferId,
    pub path: String,
    pub size: u64,
    pub revision: String,
    pub kind: FileReadKind,
    pub mime_type: String,
    pub chunk_bytes: usize,
}
impl Validate for FileReadTransfer {
    fn validate(&self) -> Result<(), ValidationError> {
        files::path(&self.path)?;
        transfer_size(self.size)?;
        files::revision(&self.revision)?;
        ensure(
            !self.mime_type.is_empty()
                && self.mime_type.encode_utf16().count() <= 100
                && self.chunk_bytes == FILE_CHUNK_BYTES
                && (self.kind != FileReadKind::Image
                    || PREVIEW_IMAGE_MIME_TYPES.contains(&self.mime_type.as_str())),
        )
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FileWriteTransfer {
    #[serde(deserialize_with = "crate::ids::wire_id")]
    pub transfer_id: TransferId,
    pub chunk_bytes: usize,
}
impl Validate for FileWriteTransfer {
    fn validate(&self) -> Result<(), ValidationError> {
        ensure(self.chunk_bytes == FILE_CHUNK_BYTES)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileChunk {
    pub offset: u64,
    pub data: String,
    pub eof: bool,
}
impl Validate for FileChunk {
    fn validate(&self) -> Result<(), ValidationError> {
        transfer_size(self.offset)?;
        chunk_size(&self.data, true)?;
        Ok(())
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransferOffset {
    pub offset: u64,
}
impl Validate for TransferOffset {
    fn validate(&self) -> Result<(), ValidationError> {
        transfer_size(self.offset)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileTransferResult {
    pub path: String,
    pub size: u64,
    pub revision: String,
}
impl Validate for FileTransferResult {
    fn validate(&self) -> Result<(), ValidationError> {
        files::path(&self.path)?;
        transfer_size(self.size)?;
        files::revision(&self.revision)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cancelled {
    pub cancelled: bool,
}
impl Validate for Cancelled {
    fn validate(&self) -> Result<(), ValidationError> {
        ensure(self.cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header(kind: FileReadKind, mime_type: &str) -> FileReadTransfer {
        FileReadTransfer {
            transfer_id: TransferId::nil(),
            path: "/a.png".into(),
            size: 4,
            revision: "0".repeat(64),
            kind,
            mime_type: mime_type.into(),
            chunk_bytes: FILE_CHUNK_BYTES,
        }
    }

    #[test]
    fn image_transfers_accept_only_raster_preview_types() {
        for mime in PREVIEW_IMAGE_MIME_TYPES {
            assert!(
                header(FileReadKind::Image, mime).validate().is_ok(),
                "{mime}"
            );
        }
        for mime in [
            "image/svg+xml",
            "image/bmp",
            "image/tiff",
            "IMAGE/PNG",
            "text/plain",
        ] {
            assert!(
                header(FileReadKind::Image, mime).validate().is_err(),
                "{mime}"
            );
        }
        assert!(header(FileReadKind::Text, "image/svg+xml")
            .validate()
            .is_ok());
        assert!(header(FileReadKind::Binary, "image/svg+xml")
            .validate()
            .is_ok());
    }
}
