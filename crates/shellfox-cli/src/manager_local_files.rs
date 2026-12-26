//! 0.9 file methods on the local host. Like the directory helpers they run in
//! the CLI process: it is the same user on the same machine. Relative paths
//! resolve against the session's (or tab's) folder, as for a peer.
use crate::{manager_local::Local, output::CliError};
use anyhow::Result;
use serde_json::{json, Value};
use shellfox_core::{SessionId, TabId};
use shellfox_files::{Access, FileService, Location};
use shellfox_remote::file_ops;
use std::path::Path;

/// The CLI's view of a files-crate failure, with the real message.
pub(crate) fn file_failure(error: shellfox_files::FileError) -> anyhow::Error {
    let code = match error.code {
        shellfox_files::ErrorCode::NotFound => "NOT_FOUND",
        shellfox_files::ErrorCode::Unsupported => "UNSUPPORTED",
        shellfox_files::ErrorCode::AccessDenied => "ACCESS_DENIED",
        shellfox_files::ErrorCode::StorageFailed => "STORAGE_FAILED",
        shellfox_files::ErrorCode::FileConflict => "FILE_CONFLICT",
        shellfox_files::ErrorCode::Validation => "VALIDATION",
    };
    CliError::coded(code, error.message, false)
}

impl Local<'_> {
    pub(crate) async fn file_path(
        &self,
        session: Option<SessionId>,
        tab: Option<TabId>,
        path: String,
    ) -> Result<String> {
        let path = match shellfox_files::home_relative(&path) {
            Some("") => home()?,
            Some(rest) => Path::new(&home()?)
                .join(rest)
                .to_str()
                .map(str::to_owned)
                .ok_or_else(|| CliError::usage("File path is not UTF-8."))?,
            None => path,
        };
        let Some(id) = session else {
            if tab.is_some() {
                return Err(CliError::usage("File tab requires a session."));
            }
            return Ok(path);
        };
        let requested = Path::new(&path);
        if requested.is_absolute() {
            return Ok(path);
        }
        if requested.has_root()
            || matches!(
                requested.components().next(),
                Some(std::path::Component::Prefix(_))
            )
        {
            return Err(CliError::usage(
                "File path needs an absolute drive or a session-relative path.",
            ));
        }
        let directories = self.directories(id, tab).await?;
        let base = &directories[0];
        Path::new(base)
            .join(requested)
            .to_str()
            .map(str::to_owned)
            .ok_or_else(|| CliError::usage("File path is not UTF-8."))
    }

    /// The tab's folder first, then the session's.
    async fn directories(&self, id: SessionId, tab: Option<TabId>) -> Result<Vec<String>> {
        let snapshot = self.snapshot().await?;
        let session = snapshot
            .sessions
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| CliError::coded("NOT_FOUND", "File session not found.", false))?;
        let mut directories = Vec::new();
        if let Some(id) = tab {
            let tab = session.tabs.iter().find(|t| t.id == id).ok_or_else(|| {
                CliError::coded("NOT_FOUND", "File tab does not belong to session.", false)
            })?;
            directories.push(tab.cwd.clone());
        }
        directories.push(session.cwd.clone());
        directories.dedup();
        Ok(directories)
    }

    pub(crate) async fn resolve_file_link(
        &self,
        input: shellfox_protocol::ResolveFileLink,
    ) -> Result<Value> {
        let directories = match input.session_id {
            Some(id) => self.directories(id, input.tab_id).await?,
            None if input.tab_id.is_some() => {
                return Err(CliError::usage("File tab requires a session."))
            }
            None => Vec::new(),
        };
        let query = shellfox_files::LinkQuery {
            path: input.path,
            directories,
            remembered: Vec::new(),
            context: input.context,
        };
        let resolution = FileService::local_desktop(Access::ReadOnly)
            .resolve_link(&query)
            .map_err(file_failure)?;
        file_ops::link_value(resolution).map_err(CliError::app)
    }

    async fn existing(
        &self,
        session: Option<SessionId>,
        tab: Option<TabId>,
        path: String,
    ) -> Result<(FileService, Location)> {
        let files = FileService::local_desktop(Access::ReadWrite);
        let path = self.file_path(session, tab, path).await?;
        let location = files
            .browser_existing(&Location { path })
            .map_err(file_failure)?;
        Ok((files, location))
    }

    pub(crate) async fn list_files(&self, input: shellfox_protocol::ListFiles) -> Result<Value> {
        let (files, location) = self
            .existing(input.session_id, input.tab_id, input.path)
            .await?;
        let list = files
            .list_page(&location, input.offset as usize)
            .map_err(file_failure)?;
        file_ops::list_value(list).map_err(CliError::app)
    }

    pub(crate) async fn read_file(&self, input: shellfox_protocol::ReadFile) -> Result<Value> {
        let (files, location) = self
            .existing(input.session_id, input.tab_id, input.path)
            .await?;
        let read = files.read_file(&location).map_err(file_failure)?;
        file_ops::read_value(read).map_err(CliError::app)
    }

    pub(crate) async fn write_file(
        &self,
        input: shellfox_protocol::files::WriteFile,
    ) -> Result<Value> {
        let path = self
            .file_path(input.session_id, input.tab_id, input.path)
            .await?;
        let written = FileService::local_desktop(Access::ReadWrite)
            .write_text(&shellfox_files::WriteText {
                path,
                text: input.text,
                revision: input.revision,
            })
            .map_err(file_failure)?;
        Ok(json!({ "path": written.path, "revision": written.revision, "size": written.size }))
    }
}

pub(crate) fn home() -> Result<String> {
    std::env::home_dir()
        .and_then(|home| home.into_os_string().into_string().ok())
        .ok_or_else(|| {
            CliError::coded("INTERNAL", "Could not determine the home directory.", false)
        })
}

pub(crate) enum Directory {
    Resolve,
    Complete,
    Create,
}
/// 0.9 resolved prompt paths against the home directory, never the CLI's cwd.
pub(crate) fn directory(path: &str, operation: Directory) -> Result<Value> {
    use shellfox_files::FileContext;
    let home = home()?;
    let context = FileContext {
        cwd: home.clone(),
        home: Some(home),
    };
    let files = FileService::local_desktop(Access::ReadWrite);
    let location = Location {
        path: path.to_owned(),
    };
    let result = match operation {
        Directory::Resolve => files
            .resolve_directory_with_context(&location, Some(&context))
            .map(|r| json!({ "cwd": r.cwd })),
        Directory::Create => files
            .create_directory_with_context(&location, Some(&context))
            .map(|r| json!({ "cwd": r.cwd })),
        Directory::Complete => files
            .complete_directory_with_context(&location, Some(&context))
            .map(|r| json!({ "matches": r.matches })),
    };
    result.map_err(file_failure)
}
