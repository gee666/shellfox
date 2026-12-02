use crate::{
    content,
    upload_inbox::SavedUpload,
    upload_marker::{UploadMarker, MARKER_NAME},
    *,
};
use std::time::SystemTime;
use uuid::Uuid;

impl UploadInbox {
    /// A fresh private directory per upload. An existing name is a conflict, never adopted.
    pub(crate) fn create_upload_directory(&self, name: &str) -> Result<crate::private::PrivateDir> {
        self.verify_root()?;
        let target = self.capability.target(name)?;
        self.capability.recheck_parent(name, &target)?;
        crate::private::create_dir(
            &target.parent.try_clone()?.into_std_file(),
            target.name.as_os_str(),
        )
    }
    pub(crate) fn remove_empty_directory(&self, id: Uuid) -> Result<()> {
        self.verify_root()?;
        match self.capability.delete(&Delete {
            path: id.to_string(),
            kind: DeleteKind::EmptyDirectory,
        }) {
            Ok(()) => Ok(()),
            Err(error) if error.code == ErrorCode::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
    /// Deletes one regular file inside upload `id`'s directory; links are refused.
    pub(crate) fn remove_upload_file(&self, id: Uuid, name: &str) -> Result<()> {
        match self.capability.delete(&Delete {
            path: format!("{id}/{name}"),
            kind: DeleteKind::File,
        }) {
            Ok(()) => Ok(()),
            Err(error) if error.code == ErrorCode::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
    /// Deletes the upload only while its name still opens the file that was saved.
    pub(crate) fn remove_saved(&self, id: Uuid, entry: &SavedUpload) -> Result<()> {
        self.verify_root()?;
        let target = self.capability.target(&entry.relative)?;
        let file = content::open_regular(&target.parent, &target.name)?;
        if HandleIdentity::from_cap_file(&file)? != entry.identity {
            return Err(FileError::conflict());
        }
        drop(file);
        drop(target);
        self.capability.delete(&Delete {
            path: entry.relative.clone(),
            kind: DeleteKind::File,
        })?;
        // Files the user added beside the upload keep its directory, and the marker, which
        // no longer names a file there, keeps a later restart from taking theirs for an upload.
        if self.holds_only_marker(id)? {
            if entry.marker {
                self.remove_upload_file(id, MARKER_NAME)?;
            }
            self.remove_empty_directory(id)?;
        } else if !entry.marker {
            let name = entry.relative.rsplit('/').next().unwrap_or_default();
            let _ = self.write_marker(id, name, Uuid::nil(), entry.saved);
        }
        Ok(())
    }
    /// Records a saved upload in its own directory; see `UploadMarker`.
    pub(crate) fn write_marker(
        &self,
        id: Uuid,
        file_name: &str,
        tab: Uuid,
        saved: SystemTime,
    ) -> Result<()> {
        let target = self.capability.target(&id.to_string())?;
        let directory = crate::private::open_dir(
            &target.parent.try_clone()?.into_std_file(),
            target.name.as_os_str(),
        )?;
        UploadMarker::new(id, file_name, tab, saved).write(directory.as_file())
    }
    fn holds_only_marker(&self, id: Uuid) -> Result<bool> {
        let (base, relative, _) = self.capability.base(&id.to_string())?;
        let directory = crate::paths::descend(base, &relative)?;
        for entry in directory.entries()? {
            if entry?.file_name() != MARKER_NAME {
                return Ok(false);
            }
        }
        Ok(true)
    }
    pub(crate) fn remove_all(&mut self, ids: Vec<Uuid>) {
        for id in ids {
            if let Some(entry) = self.saved.remove(&id) {
                let _ = self.remove_saved(id, &entry);
            }
        }
    }
    pub(crate) fn expire_saved(&mut self) {
        let Some(ttl) = self.limits.saved_ttl else {
            return;
        };
        let now = SystemTime::now();
        let expired: Vec<_> = self
            .saved
            .iter()
            .filter(|(_, entry)| now.duration_since(entry.saved).unwrap_or_default() >= ttl)
            .map(|(id, _)| *id)
            .collect();
        self.remove_all(expired);
    }
}
