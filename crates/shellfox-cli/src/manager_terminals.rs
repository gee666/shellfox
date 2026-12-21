//! `terminals` commands: metadata calls, and one-shot writes that never start a shell.
use super::*;
use crate::{manager_local_terminal::controlled_elsewhere, node_run::can_confirm};

pub(super) async fn terminals(host: &Host<'_>, op: TerminalOp, options: &Options) -> Result<Value> {
    Ok(match op {
        TerminalOp::List { session, tab } => {
            let listed = match session {
                None => tabs(
                    snapshot(host).await?["sessions"]
                        .as_array()
                        .map_or(&[][..], Vec::as_slice),
                ),
                Some(target) => {
                    let explicit = matches!(target, Target::Id(_));
                    let id = session_id(host, target).await?;
                    match find_session(&snapshot(host).await?, id) {
                        Ok(session) => session["tabs"].clone(),
                        Err(_) if !explicit => json!([]),
                        Err(error) => return Err(error),
                    }
                }
            };
            crate::subtabs::list(host, listed, tab).await?
        }
        TerminalOp::Create {
            session,
            parent,
            title,
            profile,
            cwd,
        } => {
            let (id, parent) = match parent {
                Some(parent) => {
                    let (id, parent) = crate::subtabs::place(host, session, parent).await?;
                    (id, Some(parent))
                }
                None => (
                    session_id(host, session.unwrap_or(Target::Current)).await?,
                    None,
                ),
            };
            let mut payload = json!({ "sessionId": id });
            if let Some(parent) = parent {
                payload["parentId"] = json!(parent);
            }
            if let Some(title) = title {
                payload["title"] = json!(title);
            }
            if let Some(profile) = profile {
                payload["profileId"] = json!(profile);
            }
            if let Some(path) = cwd {
                let directory = host
                    .call(call("resolveDirectory", json!({ "path": path }))?)
                    .await?;
                payload["cwd"] = directory["cwd"].clone();
            }
            host.call(call("addTab", payload)?).await?
        }
        TerminalOp::Rename {
            session,
            tab,
            title,
        } => {
            let id = session_id(host, session).await?;
            host.call(call(
                "renameTab",
                json!({ "sessionId": id, "tabId": tab, "title": title }),
            )?)
            .await?
        }
        TerminalOp::Reorder { session, tabs } => {
            let id = session_id(host, session).await?;
            host.call(call(
                "reorderTabs",
                json!({ "sessionId": id, "tabIds": tabs }),
            )?)
            .await?
        }
        TerminalOp::Close(tab) => {
            if !options.yes {
                can_confirm(options.json, &format!("Close terminal {tab}"))?;
                // The close takes every subtab with it. Without the links the
                // prompt just leaves out the count.
                let links = crate::subtabs::links(host).await.ok().flatten();
                let count = links.map_or(0, |links| crate::subtabs::descendants(&links, tab));
                let what = match count {
                    0 => format!("Close terminal {tab}"),
                    1 => format!("Close terminal {tab} and its subtab"),
                    count => format!("Close terminal {tab} and its {count} subtabs"),
                };
                confirm(options.json, false, &what)?;
            }
            if let Host::Local(local) = host {
                return local.close_tab(tab, None).await;
            }
            let generation = generation(host, tab).await?;
            host.call(call(
                "closeTab",
                json!({ "tabId": tab, "generation": generation }),
            )?)
            .await?
        }
        TerminalOp::Read(input) => host.call(Call::ReadTerminal(input)).await?,
        TerminalOp::Start(spawn) => json!(crate::terminal_run::start(host, *spawn).await?),
        TerminalOp::Open {
            tab,
            session,
            parent,
        } => json!(crate::terminal_run::open(host, tab, session, parent).await?),
        TerminalOp::Detach(tab) => json!(crate::terminal_run::detach(host, tab).await?),
        TerminalOp::ListDetached => json!(crate::terminal_run::detached(host).await?),
        TerminalOp::Write { tab, data, take } => {
            let data = match data {
                Some(data) => data,
                None => crate::node_args::read_stdin(65536)?,
            };
            if data.is_empty() || data.len() > 65536 || data.contains('\0') {
                return Err(CliError::usage(
                    "Terminal input must be nonempty and fit within 64 KiB.",
                ));
            }
            match host {
                Host::Local(local) => write_local(local, tab, data, take).await?,
                Host::Peer(_) => {
                    let identity =
                        json!({ "tabId": tab, "generation": generation(host, tab).await? });
                    write_peer(host, identity, data, take).await?
                }
            }
        }
    })
}

/// The open terminal's generation; 0.9 never started a shell to close or write to one.
async fn generation(host: &Host<'_>, tab: TabId) -> Result<Value> {
    let missing = || not_found("Open embedded terminal not found.");
    match host {
        Host::Local(local) => Ok(json!(local.live(tab).await?.ok_or_else(missing)?)),
        Host::Peer(_) => {
            let snapshot = snapshot(host).await?;
            let sessions = snapshot["sessions"]
                .as_array()
                .map_or(&[][..], Vec::as_slice);
            let all = tabs(sessions);
            let found = all
                .as_array()
                .into_iter()
                .flatten()
                .find(|t| t["id"] == tab.to_string());
            found
                .map(|t| t["generation"].clone())
                .filter(|g| g.is_string())
                .ok_or_else(missing)
        }
    }
}

fn control_required() -> anyhow::Error {
    CliError::coded(
        "TERMINAL_CONTROL_REQUIRED",
        "Another client is controlling this terminal. Use --take to switch control explicitly.",
        false,
    )
}
fn uncertain() -> anyhow::Error {
    CliError::coded(
        "TARGET_LOST",
        "Terminal input delivery is uncertain; input was not retried. Inspect the terminal before sending it again.",
        false,
    )
}

/// One write, never retried. Joining is free; taking control needs --take.
async fn write_local(local: &Local<'_>, tab: TabId, data: String, take: bool) -> Result<Value> {
    let missing = || CliError::coded("NOT_FOUND", "Open embedded terminal not found.", false);
    let generation = local.live(tab).await?.ok_or_else(missing)?;
    let attach = |takeover| local.0.execute(LocalApiRequest::Attach { tab, takeover });
    let attachment = match attach(false).await {
        Ok(LocalApiResponse::Attachment(attachment)) => attachment,
        Err(error) if !controlled_elsewhere(&error) => return Err(error),
        Err(_) if take => match attach(true).await? {
            LocalApiResponse::Attachment(attachment) => attachment,
            _ => return Err(control_required()),
        },
        _ => return Err(control_required()),
    };
    // Write only to the shell that was found open, never to a newer one.
    if attachment.generation != generation {
        let _ = local.0.execute(LocalApiRequest::Detach {}).await;
        return Err(CliError::coded(
            "TARGET_LOST",
            "This terminal generation is stale.",
            false,
        ));
    }
    let input = LocalApiRequest::Input {
        tab,
        attachment,
        bytes: data.into_bytes(),
    };
    let written = local.0.execute(input).await;
    // Give control back at once; the shell keeps running.
    let _ = local.0.execute(LocalApiRequest::Detach {}).await;
    match written {
        Ok(LocalApiResponse::Done {}) => Ok(json!({ "written": true })),
        _ => Err(uncertain()),
    }
}

pub(crate) async fn write_peer(
    host: &Host<'_>,
    identity: Value,
    data: String,
    take: bool,
) -> Result<Value> {
    let mut attachment = host.call(call("attachTerminal", identity.clone())?).await?;
    let result = async {
        if attachment["control"] == "blocked" && take {
            host.call(call("takeTerminalControl", identity.clone())?)
                .await?;
            attachment = host.call(call("attachTerminal", identity.clone())?).await?;
        }
        if attachment["control"] != "owned" {
            return Err(control_required());
        }
        let mut payload = identity.clone();
        payload["controlEpoch"] = attachment["controlEpoch"].clone();
        payload["data"] = json!(data);
        if let Some(settled) = attachment.get("settledAt") {
            payload["settledAt"] = settled.clone();
        }
        // As in 0.9, the peer's own refusal (a stale generation too) passes
        // through; an unanswered request already says its outcome is unknown.
        match host.call(call("writeTerminal", payload)?).await {
            Ok(value) => Ok(value),
            Err(error) if error.downcast_ref::<CliError>().is_some() => Err(error),
            Err(_) => Err(uncertain()),
        }
    }
    .await;
    let _ = host.call(call("detachTerminal", identity)?).await;
    result
}
