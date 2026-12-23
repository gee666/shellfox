//! Subtabs from the CLI: where a new subtab goes, and the parent links a host
//! reports beside its snapshot (`getTabParents`).
use crate::{
    manager,
    manager_args::{Parent, Target},
    manager_run::{marker, session_id, snapshot, Host},
    output::{mode, CliError, Mode},
    tab_tree_view::rows,
};
use anyhow::Result;
use serde_json::{json, Value};
use shellfox_core::{SessionId, TabId, TabTree};
use std::collections::HashMap;

/// Subtab ID to parent ID, as the host reports them.
pub(crate) type Links = HashMap<String, String>;

fn not_found(message: &str) -> anyhow::Error {
    CliError::coded("NOT_FOUND", message, false)
}

/// The session and parent of a new subtab. The parent names the session; an
/// explicit, different session is a usage error.
pub(crate) async fn place(
    host: &Host<'_>,
    session: Option<Target>,
    parent: Parent,
) -> Result<(SessionId, TabId)> {
    let parent = match parent {
        Parent::Tab(id) => id,
        Parent::Current if matches!(host, Host::Peer(_)) => {
            return Err(CliError::usage(
                "--subtab needs a local terminal. Name a remote parent with --parent.",
            ))
        }
        Parent::Current => {
            marker("--subtab runs inside a Shellfox terminal. Elsewhere, use --parent UUID.")?
        }
    };
    // Never send a parent to a host that would reject the field.
    if links(host).await?.is_none() {
        return Err(CliError::coded(
            "UNSUPPORTED",
            "This host does not support subtabs. Update Shellfox on it.",
            false,
        ));
    }
    let snapshot = snapshot(host).await?;
    let owner = snapshot["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|session| {
            session["tabs"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|tab| tab["id"] == parent.to_string())
        })
        .and_then(|session| session["id"].as_str()?.parse::<SessionId>().ok())
        .ok_or_else(|| not_found("Parent terminal not found."))?;
    if let Some(target) = session {
        if session_id(host, target).await? != owner {
            return Err(CliError::usage(
                "The parent terminal is in another session.",
            ));
        }
    }
    Ok((owner, parent))
}

/// The folder a new tab of `session` opens in: its parent's, else the session's.
pub(crate) async fn folder(
    host: &Host<'_>,
    session: SessionId,
    parent: Option<TabId>,
) -> Result<String> {
    let snapshot = snapshot(host).await?;
    let by_id = |rows: &Value, id: String| {
        rows.as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == id))
            .cloned()
    };
    let found = by_id(&snapshot["sessions"], session.to_string())
        .ok_or_else(|| not_found("Session not found."))?;
    let owner = match parent {
        Some(parent) => by_id(&found["tabs"], parent.to_string())
            .ok_or_else(|| not_found("Parent terminal not found."))?,
        None => found,
    };
    owner["cwd"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(crate::manager_local::unexpected)
}

/// The host's subtab links. None when the host predates subtabs and doesn't
/// know the method; it then has none.
pub(crate) async fn links(host: &Host<'_>) -> Result<Option<Links>> {
    match host.call(manager::parse("getTabParents", json!({}))?).await {
        Ok(value) => Ok(Some(
            value["tabs"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|link| {
                    let tab = link["tabId"].as_str()?;
                    Some((tab.to_owned(), link["parentId"].as_str()?.to_owned()))
                })
                .collect(),
        )),
        Err(error) if predates(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether a failed `getTabParents` says the host predates subtabs.
fn predates(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<CliError>()
        .and_then(CliError::app_error)
        .is_some_and(|error| shellfox_client::predates_subtabs(&error))
}

/// Adds `parentId` to every tab record that has a parent.
pub(crate) fn merge(tabs: &mut [Value], links: &Links) {
    for tab in tabs {
        let parent = tab["id"].as_str().and_then(|id| links.get(id)).cloned();
        if let (Some(parent), Some(tab)) = (parent, tab.as_object_mut()) {
            tab.insert("parentId".into(), json!(parent));
        }
    }
}

/// `merge` for the tabs of every session record in `sessions`.
pub(crate) async fn merge_sessions(host: &Host<'_>, sessions: &mut Value) -> Result<()> {
    let links = links(host).await?.unwrap_or_default();
    for session in sessions.as_array_mut().into_iter().flatten() {
        if let Some(tabs) = session["tabs"].as_array_mut() {
            merge(tabs, &links);
        }
    }
    Ok(())
}

/// How many subtabs, at any depth, `tab` has.
pub(crate) fn descendants(links: &Links, tab: TabId) -> usize {
    let id = |text: &String| text.parse::<TabId>().ok();
    let children = links
        .iter()
        .filter_map(|(child, parent)| Some((id(child)?, Some(id(parent)?))));
    // A parent that is no subtab itself is top-level.
    let tops = links
        .values()
        .filter(|parent| !links.contains_key(*parent))
        .filter_map(|parent| Some((id(parent)?, None)));
    TabTree::new(tops.chain(children)).descendant_count(tab)
}

/// `terminals list`: a flat list with `parentId`, or in human output a tree
/// once any listed tab has a parent. `top` keeps one tab and its subtabs.
pub(crate) async fn list(host: &Host<'_>, tabs: Value, top: Option<TabId>) -> Result<Value> {
    let Value::Array(mut tabs) = tabs else {
        return Ok(tabs);
    };
    merge(&mut tabs, &links(host).await?.unwrap_or_default());
    Ok(Value::Array(arrange(tabs, top, mode() == Mode::Human)?))
}

/// Human output draws the tree into the titles; JSON keeps the flat order.
fn arrange(tabs: Vec<Value>, top: Option<TabId>, human: bool) -> Result<Vec<Value>> {
    let mut rows = rows(&tabs, top).ok_or_else(|| not_found("Terminal not found."))?;
    if !human || !tabs.iter().any(|tab| tab.get("parentId").is_some()) {
        rows.sort_by_key(|row| row.index);
        return Ok(rows
            .into_iter()
            .map(|row| tabs[row.index].clone())
            .collect());
    }
    Ok(rows
        .into_iter()
        .map(|row| {
            let mut tab = tabs[row.index].clone();
            let title = tab["title"].as_str().unwrap_or_default();
            tab["title"] = json!(format!("{}{title}", row.prefix));
            tab
        })
        .collect())
}

#[cfg(test)]
#[path = "subtabs_tests.rs"]
mod tests;
