//! `terminals start|run|wait|open|detach` and `terminals list --detached`:
//! terminals that run a program, take extra variables, or run without a
//! session. `run` and `wait` follow the terminal until its program exits and
//! end with its exit code, so scripts use them like a child process.
use crate::{
    manager_args::{Parent, Target},
    manager_local::{unexpected, Local},
    manager_run::{session_id, Host},
    output::{print_value, CliError},
    terminal_spawn_args::{Follow, Spawn},
};
use anyhow::Result;
use serde_json::json;
use shellfox_core::TabId;
use shellfox_protocol::{ReadTerminal, ScreenState, TerminalRead};
use shellfox_service::{
    local::LocalClient,
    local_api::{LocalApiRequest, LocalApiResponse, TerminalRecord},
};
use std::io::Write;

/// Terminal records are local: their output and state never cross `--host`.
pub(crate) fn local_only<'a>(host: &'a Host<'a>, operation: &str) -> Result<&'a Local<'a>> {
    match host {
        Host::Local(local) => Ok(local),
        Host::Peer(_) => Err(CliError::coded(
            "UNSUPPORTED",
            format!("terminals {operation} is not available with --host."),
            false,
        )),
    }
}

async fn record(local: &Local<'_>, request: LocalApiRequest) -> Result<TerminalRecord> {
    match local.0.execute(request).await? {
        LocalApiResponse::Terminal(record) => Ok(record),
        _ => Err(unexpected()),
    }
}

/// Starts `spawn` and returns its record once it runs.
pub(crate) async fn start(host: &Host<'_>, spawn: Spawn) -> Result<TerminalRecord> {
    let local = local_only(host, "start")?;
    let mut input = spawn.input;
    (input.session_id, input.parent_tab_id) = match (spawn.parent, spawn.session) {
        (Some(parent), session) => {
            let (session, parent) = crate::subtabs::place(host, session, parent).await?;
            (Some(session), Some(parent))
        }
        (None, Some(target)) => (Some(session_id(host, target).await?), None),
        (None, None) => (None, None),
    };
    if let (true, Some(session)) = (spawn.inherit_folder, input.session_id) {
        input.cwd = crate::subtabs::folder(host, session, input.parent_tab_id).await?;
    }
    record(local, LocalApiRequest::Spawn { input }).await
}

/// Adds a detached terminal to a session, as a subtab of `parent` if set.
/// Without a session the parent's is used.
pub(crate) async fn open(
    host: &Host<'_>,
    tab: TabId,
    session: Option<Target>,
    parent: Option<TabId>,
) -> Result<TerminalRecord> {
    let local = local_only(host, "open")?;
    let (session, parent) = match parent {
        Some(parent) => {
            let (session, parent) =
                crate::subtabs::place(host, session, Parent::Tab(parent)).await?;
            (session, Some(parent))
        }
        None => (
            session_id(host, session.unwrap_or(Target::Current)).await?,
            None,
        ),
    };
    let request = LocalApiRequest::MoveTerminal {
        tab,
        session: Some(session),
        parent,
    };
    record(local, request).await
}

/// Takes a terminal out of its session; it keeps running.
pub(crate) async fn detach(host: &Host<'_>, tab: TabId) -> Result<TerminalRecord> {
    let local = local_only(host, "detach")?;
    let request = LocalApiRequest::MoveTerminal {
        tab,
        session: None,
        parent: None,
    };
    record(local, request).await
}

pub(crate) async fn detached(host: &Host<'_>) -> Result<Vec<TerminalRecord>> {
    local_only(host, "list --detached")?.detached().await
}

/// `run` streams the program's output and `wait` discards it. Human mode
/// ends with the program's exit code; `--json` prints it in one record.
pub async fn follow(client: &LocalClient, command: Follow, json: bool) -> Result<i32> {
    let local = Local::new(client);
    let host = Host::Local(local);
    match command {
        Follow::Run(spawn) => {
            let attached = spawn.session.is_some() || spawn.parent.is_some();
            let started = start(&host, *spawn).await?;
            let tab = started.tab_id;
            let sink = if json {
                Sink::Collect(String::new(), false)
            } else {
                Sink::Stdout
            };
            let finished = tokio::select! {
                finished = read_to_exit(client, tab, sink) => Some(finished),
                interrupted = tokio::signal::ctrl_c() => {
                    interrupted?;
                    None
                }
            };
            // As for a child process, an interrupted program stops. A detached
            // run was this command's own: nothing else can see it afterwards.
            if finished.is_none() || !attached {
                let _ = client.execute(LocalApiRequest::CloseTab { id: tab }).await;
            }
            let Some(finished) = finished else {
                return Ok(130);
            };
            let (read, sink, truncated) = finished?;
            let code = exit_code(read.exit_code)?;
            if !json {
                return Ok(code);
            }
            let Sink::Collect(output, dropped) = sink else {
                return Err(unexpected());
            };
            print_value(&json!({
                "tabId": tab,
                "sessionId": started.session_id,
                "exitCode": read.exit_code,
                "output": output,
                "truncated": truncated || dropped,
            }))?;
            Ok(0)
        }
        Follow::Wait { tab, timeout } => {
            let waited = read_to_exit(client, tab, Sink::Discard);
            let (read, ..) = match timeout {
                Some(limit) => tokio::time::timeout(limit, waited).await.map_err(|_| {
                    CliError::coded("TIMEOUT", "The terminal is still running.", true)
                })??,
                None => waited.await?,
            };
            let code = exit_code(read.exit_code)?;
            if json {
                print_value(&json!({ "tabId": tab, "exitCode": read.exit_code }))?;
                return Ok(0);
            }
            Ok(code)
        }
    }
}

/// `run --json` keeps the last 16 MiB of output, where errors usually are.
const COLLECTED_BYTES: usize = 16 * 1024 * 1024;
enum Sink {
    Stdout,
    /// The output, and whether its start was dropped.
    Collect(String, bool),
    Discard,
}
impl Sink {
    fn write(&mut self, text: &str) -> Result<()> {
        match self {
            Self::Stdout => {
                let mut stdout = std::io::stdout().lock();
                stdout.write_all(text.as_bytes())?;
                stdout.flush()?;
            }
            Self::Collect(output, dropped) => {
                output.push_str(text);
                if output.len() > COLLECTED_BYTES {
                    let cut = output.ceil_char_boundary(output.len() - COLLECTED_BYTES);
                    output.drain(..cut);
                    *dropped = true;
                }
            }
            Self::Discard => {}
        }
        Ok(())
    }
}

/// Reads until the terminal closed and a later read found nothing new: the
/// read that saw it close may have been answered before its last output.
/// True when output fell behind and a screen snapshot stood in for it.
async fn read_to_exit(
    client: &LocalClient,
    tab: TabId,
    mut sink: Sink,
) -> Result<(TerminalRead, Sink, bool)> {
    let mut after = None;
    let mut generation = None;
    let mut truncated = false;
    let mut closed = false;
    loop {
        let input = ReadTerminal {
            tab_id: tab,
            after_sequence: after,
            generation,
        };
        let read = match client.execute(LocalApiRequest::ReadNext { input }).await {
            Ok(LocalApiResponse::TerminalRead(read)) => *read,
            Ok(_) => return Err(unexpected()),
            // A shell tab goes with its shell, exit code and all.
            Err(error) if generation.is_some() && gone(&error) => {
                return Err(CliError::coded(
                    "TARGET_LOST",
                    "The shell exited and its tab closed. Shell tabs keep no exit code.",
                    false,
                ))
            }
            Err(error) => return Err(error),
        };
        if generation.is_some_and(|known| known != read.generation) {
            return Err(CliError::coded(
                "TARGET_LOST",
                "The terminal restarted while it was followed.",
                false,
            ));
        }
        let fresh = !read.chunks.is_empty() || read.snapshot == Some(true);
        if read.snapshot == Some(true) {
            truncated = true;
            for chunk in &read.snapshot_chunks {
                sink.write(&chunk.data)?;
            }
        }
        for chunk in &read.chunks {
            sink.write(&chunk.data)?;
        }
        generation = Some(read.generation);
        after = Some(read.last_sequence);
        if read.state == ScreenState::Closed {
            if closed && !fresh {
                return Ok((read, sink, truncated));
            }
            closed = true;
        }
    }
}

fn gone(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<shellfox_service::local::LocalRequestFailure>()
        .is_some_and(|failure| failure.error.code == shellfox_protocol::ErrorCode::NotFound)
}

fn exit_code(code: Option<i64>) -> Result<i32> {
    let code = code.ok_or_else(|| {
        CliError::coded(
            "NATIVE_UNAVAILABLE",
            "The terminal closed without an exit status.",
            false,
        )
    })?;
    // Windows reports a DWORD; a shell sees its bits as a signed status.
    #[cfg(windows)]
    return Ok(u32::try_from(code).map_or(1, |status| status as i32));
    #[cfg(not(windows))]
    return Ok(i32::try_from(code).unwrap_or(1));
}
