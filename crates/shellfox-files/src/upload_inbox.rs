use crate::*;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};
use uuid::Uuid;

pub struct UploadInbox {
    pub(crate) root: PathBuf,
    pub(crate) capability: Arc<FileService>,
    pub(crate) limits: UploadLimits,
    pub(crate) registry: TransferRegistry,
    pub(crate) pending: HashMap<Uuid, PendingUpload>,
    /// Finished uploads, from this run and earlier ones.
    pub(crate) saved: HashMap<Uuid, SavedUpload>,
    pub(crate) disposed: bool,
}
#[derive(Clone)]
pub(crate) struct PendingUpload {
    pub actor: UploadActor,
    pub transfer_id: Uuid,
    pub file_name: String,
    pub size: u64,
    pub touched: Instant,
}
pub(crate) struct SavedUpload {
    pub relative: String,
    pub size: u64,
    /// When Shellfox finished saving it: the marker's time, or the file's modification time
    /// for an upload from a build that wrote no marker.
    pub saved: SystemTime,
    /// The terminal tab it was sent to; unknown without a marker.
    pub tab: Option<Uuid>,
    pub identity: HandleIdentity,
    pub marker: bool,
    /// The reply to repeat for a retried finish. Uploads from an earlier run have none.
    pub completion: Option<(UploadActor, UploadFinished)>,
}
impl UploadInbox {
    pub fn open(root: impl AsRef<Path>, limits: UploadLimits) -> Result<Self> {
        limits.validate()?;
        let root = root.as_ref().to_path_buf();
        crate::paths::validate(&crate::paths::display(&root)?)?;
        if !root.is_absolute() || root.file_name().is_none() {
            return Err(FileError::denied());
        }
        let capability = FileService::private_root(&root)?;
        let mut registry = TransferRegistry::new(TransferLimits {
            max_file_bytes: limits.max_file_bytes,
            idle_ttl: limits.active_ttl,
        })?;
        registry.staging_limit = (512 * 1024 * 1024).max(limits.max_file_bytes * 2);
        let mut inbox = Self {
            root,
            capability,
            limits,
            registry,
            pending: HashMap::new(),
            saved: HashMap::new(),
            disposed: false,
        };
        inbox.restore()?;
        inbox.expire_saved();
        Ok(inbox)
    }
    /// Applies a new retention at once: uploads already older than `saved_ttl` are deleted.
    pub fn set_retention(&mut self, saved_ttl: Option<Duration>) -> Result<()> {
        if !crate::upload_contracts::valid_retention(saved_ttl) {
            return Err(FileError::new(
                ErrorCode::Validation,
                "Invalid upload retention.",
            ));
        }
        self.limits.saved_ttl = saved_ttl;
        self.expire_saved();
        Ok(())
    }
    pub fn retention(&self) -> Option<Duration> {
        self.limits.saved_ttl
    }
    /// Deletes finished uploads past the retention and, unless uploads are kept forever,
    /// those whose terminal tab no longer exists. An upload that cannot be deleted safely is
    /// left on disk and forgotten until the next restart.
    pub fn expire(&mut self, tab_exists: &dyn Fn(Uuid) -> bool) -> Result<()> {
        if self.disposed {
            return Err(FileError::denied());
        }
        self.verify_root()?;
        self.expire_saved();
        if self.limits.saved_ttl.is_some() {
            let ended: Vec<_> = self
                .saved
                .iter()
                .filter(|(_, entry)| entry.tab.is_some_and(|tab| !tab_exists(tab)))
                .map(|(id, _)| *id)
                .collect();
            self.remove_all(ended);
        }
        Ok(())
    }
    /// When the oldest finished upload reaches the retention. `None` when nothing expires.
    pub fn next_expiry(&self) -> Option<SystemTime> {
        let ttl = self.limits.saved_ttl?;
        self.saved.values().map(|entry| entry.saved + ttl).min()
    }
    pub fn root_path(&self) -> &Path {
        &self.root
    }
    pub fn usage(&self) -> UploadUsage {
        UploadUsage {
            active: self.pending.len(),
            saved: self.saved.len(),
            reserved_bytes: self.pending.values().map(|entry| entry.size).sum::<u64>()
                + self.saved.values().map(|entry| entry.size).sum::<u64>(),
        }
    }
    pub(crate) fn authorized(
        &self,
        actor: &UploadActor,
        auth: &dyn UploadAuthorization,
    ) -> Result<()> {
        if self.disposed {
            return Err(FileError::denied());
        }
        self.verify_root()?;
        auth.check(actor)
    }
    pub(crate) fn verify_root(&self) -> Result<()> {
        self.capability.authorized(true)?;
        let (base, relative, _) = self.capability.base(".")?;
        let directory = crate::paths::descend(base, &relative)?;
        crate::private::require_private_dir(&directory.into_std_file())?;
        Ok(())
    }
    pub(crate) fn selected(&self, actor: &UploadActor, id: Uuid) -> Result<PendingUpload> {
        let entry = self
            .pending
            .get(&id)
            .ok_or_else(crate::transfer_registry::missing)?;
        if &entry.actor != actor {
            return Err(crate::transfer_registry::missing());
        }
        Ok(entry.clone())
    }
    pub fn cancel(&mut self, actor: &UploadActor, input: &UploadIdentity) -> Result<()> {
        let entry = self.selected(actor, input.upload_id)?;
        self.pending.remove(&input.upload_id);
        let _ = self.registry.cancel(
            &entry.actor.connection,
            &TransferIdentity {
                transfer_id: entry.transfer_id,
            },
        );
        self.remove_empty_directory(input.upload_id)
    }
    pub fn cancel_actor(&mut self, owner: &str) -> Result<()> {
        let ids: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, entry)| entry.actor.connection.owner() == owner)
            .map(|(id, _)| *id)
            .collect();
        self.registry.cancel_actor(owner);
        for id in ids {
            self.pending.remove(&id);
            self.remove_empty_directory(id)?;
        }
        Ok(())
    }
    /// The provider must validate all stored actors, not just one request's connection.
    pub fn sweep(&mut self, auth: &dyn UploadAuthorization) -> Result<()> {
        if self.disposed {
            return Err(FileError::denied());
        }
        let ids: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, entry)| {
                entry.touched.elapsed() > self.limits.active_ttl
                    || auth.check(&entry.actor).is_err()
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(entry) = self.pending.remove(&id) {
                let _ = self.registry.cancel(
                    &entry.actor.connection,
                    &TransferIdentity {
                        transfer_id: entry.transfer_id,
                    },
                );
                self.remove_empty_directory(id)?;
            }
        }
        self.expire_saved();
        Ok(())
    }
    pub fn dispose(&mut self) -> Result<()> {
        self.disposed = true;
        self.registry.dispose();
        let ids: Vec<_> = self.pending.keys().copied().collect();
        self.pending.clear();
        for id in ids {
            self.remove_empty_directory(id)?;
        }

        Ok(())
    }
}
#[derive(Debug, Clone)]
pub struct UploadUsage {
    pub active: usize,
    pub saved: usize,
    pub reserved_bytes: u64,
}
impl Drop for UploadInbox {
    fn drop(&mut self) {
        let _ = self.dispose();
    }
}
