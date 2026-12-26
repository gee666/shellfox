use super::{failure, host_error};
use crate::Service;
use shellfox_protocol::{self as wire, AppError, ErrorCode, SessionId, TabId};
use shellfox_remote::{capability_unavailable, file_ops, Actor};
use std::path::Path;

#[cfg(test)]
mod tests;

/// `~` and `~/…` name the host account's home for every client and file command.
fn expand_home(path: &mut String, home: Option<&str>) -> Result<(), AppError> {
    let Some(rest) = shellfox_files::home_relative(path) else {
        return Ok(());
    };
    let home = home.ok_or_else(|| capability_unavailable("home directory"))?;
    *path = if rest.is_empty() {
        home.to_owned()
    } else {
        Path::new(home)
            .join(rest)
            .to_str()
            .ok_or_else(|| failure(ErrorCode::Validation, "File path is not UTF-8."))?
            .to_owned()
    };
    Ok(())
}

/// The session's directory and, for a tab, that tab's launch directory.
fn launch_directories(
    service: &Service,
    session: Option<SessionId>,
    tab: Option<TabId>,
) -> Result<Option<(String, Option<String>)>, AppError> {
    let Some(id) = session else {
        return if tab.is_none() {
            Ok(None)
        } else {
            Err(failure(
                ErrorCode::Validation,
                "File tab requires a session.",
            ))
        };
    };
    let snapshot = service.host().snapshot().map_err(host_error)?;
    let session = snapshot
        .sessions
        .iter()
        .find(|s| s.id == id)
        .ok_or_else(|| failure(ErrorCode::NotFound, "File session not found."))?;
    let tab = match tab {
        Some(id) => Some(
            session
                .tabs
                .iter()
                .find(|t| t.id == id)
                .ok_or_else(|| {
                    failure(ErrorCode::NotFound, "File tab does not belong to session.")
                })?
                .cwd
                .clone(),
        ),
        None => None,
    };
    Ok(Some((session.cwd.clone(), tab)))
}

fn resolve_path(
    service: &Service,
    home: Option<&str>,
    session: Option<SessionId>,
    tab: Option<TabId>,
    path: &mut String,
) -> Result<(), AppError> {
    expand_home(path, home)?;
    let Some((session_cwd, tab_cwd)) = launch_directories(service, session, tab)? else {
        return Ok(());
    };
    let base = tab_cwd.unwrap_or(session_cwd);
    let requested = Path::new(path);
    if !requested.is_absolute() {
        if requested.has_root()
            || matches!(
                requested.components().next(),
                Some(std::path::Component::Prefix(_))
            )
        {
            return Err(failure(
                ErrorCode::Validation,
                "File path needs an absolute drive or a session-relative path.",
            ));
        }
        *path = Path::new(&base)
            .join(requested)
            .to_str()
            .ok_or_else(|| failure(ErrorCode::Validation, "File path is not UTF-8."))?
            .to_owned();
    }
    Ok(())
}
/// Tries the tab's live directory (OSC 7) before the launch directories.
pub fn resolve_link(
    service: &Service,
    actor: &Actor,
    input: wire::ResolveFileLink,
) -> Result<serde_json::Value, AppError> {
    let mut directories: Vec<String> = input
        .tab_id
        .and_then(|tab| service.reported_directory(tab))
        .into_iter()
        .collect();
    if let Some((session_cwd, tab_cwd)) =
        launch_directories(service, input.session_id, input.tab_id)?
    {
        directories.extend(tab_cwd);
        directories.push(session_cwd);
    }
    directories.dedup();
    file_ops::resolve_link(
        actor,
        &shellfox_files::LinkQuery {
            path: input.path,
            directories,
            remembered: Vec::new(),
            context: input.context,
        },
    )
}
pub fn list(
    service: &Service,
    home: Option<&str>,
    actor: &Actor,
    mut input: wire::ListFiles,
) -> Result<serde_json::Value, AppError> {
    resolve_path(
        service,
        home,
        input.session_id,
        input.tab_id,
        &mut input.path,
    )?;
    file_ops::list(actor, &input.path, input.offset)
}
pub fn read(
    service: &Service,
    home: Option<&str>,
    actor: &Actor,
    mut input: wire::ReadFile,
) -> Result<serde_json::Value, AppError> {
    resolve_path(
        service,
        home,
        input.session_id,
        input.tab_id,
        &mut input.path,
    )?;
    file_ops::read(actor, &input.path)
}
pub fn write(
    service: &Service,
    home: Option<&str>,
    actor: &Actor,
    mut input: wire::files::WriteFile,
) -> Result<serde_json::Value, AppError> {
    resolve_path(
        service,
        home,
        input.session_id,
        input.tab_id,
        &mut input.path,
    )?;
    file_ops::write(actor, &input)
}
pub fn directory(
    service: &Service,
    home: Option<&str>,
    actor: &Actor,
    mut input: wire::CreateDirectory,
) -> Result<serde_json::Value, AppError> {
    resolve_path(
        service,
        home,
        input.session_id,
        input.tab_id,
        &mut input.path,
    )?;
    shellfox_remote::directories::create(actor, &input, home)
}
pub fn asset(
    service: &Service,
    home: Option<&str>,
    actor: &Actor,
    mut input: wire::ReadFileAsset,
) -> Result<serde_json::Value, AppError> {
    resolve_path(
        service,
        home,
        input.session_id,
        input.tab_id,
        &mut input.path,
    )?;
    shellfox_remote::assets::read(actor, &input)
}
pub fn image(
    service: &Service,
    home: Option<&str>,
    actor: &Actor,
    mut input: wire::WriteImageFile,
) -> Result<serde_json::Value, AppError> {
    resolve_path(
        service,
        home,
        input.session_id,
        input.tab_id,
        &mut input.path,
    )?;
    shellfox_remote::assets::write(actor, &input)
}
pub fn transfer(
    service: &Service,
    home: Option<&str>,
    actor: &Actor,
    mut command: wire::RemoteCommand,
    transfers: &mut Option<shellfox_remote::RemoteTransfers>,
) -> Result<serde_json::Value, AppError> {
    match &mut command {
        wire::RemoteCommand::BeginFileRead(input) => resolve_path(
            service,
            home,
            input.session_id,
            input.tab_id,
            &mut input.path,
        )?,
        wire::RemoteCommand::BeginFileWrite(input) => resolve_path(
            service,
            home,
            input.session_id,
            input.tab_id,
            &mut input.path,
        )?,
        _ => {}
    }
    transfers
        .as_mut()
        .ok_or_else(|| {
            shellfox_remote::capability_unavailable(
                "owner-private transfer journal not initialized",
            )
        })?
        .request(actor, &command)
}
