use crate::{
    args::{Args, Command},
    attach,
};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use shellfox_core::Snapshot;
use shellfox_service::{
    local::{self, LocalClient},
    local_api::{LocalApiRequest, LocalApiResponse},
    startup_error::StartupError,
};

/// The host owner stays on this thread, outside block_on, like the desktop host.
/// A root refused for unexpected items is repaired as agreed, by flag or on a
/// terminal prompt, and the start resumes in this process. The repair acts
/// only on the items the refusal named.
pub fn serve(
    args: Args,
    runtime: &tokio::runtime::Runtime,
    interactive: bool,
    ready: impl FnOnce(),
) -> Result<i32> {
    let mut ready = Some(ready);
    let mut agreed = args.repair;
    loop {
        let remote = args
            .application
            .remote_options(std::env::current_exe()?, false)?;
        let served = local::LocalBootstrap::serve_foreground(
            &args.data_dir,
            &args.helper,
            args.helper_sha256,
            remote,
            runtime,
            || {
                if let Some(ready) = ready.take() {
                    ready();
                }
            },
        );
        let Err(error) = served else { return Ok(0) };
        let Some(refusal @ StartupError::DataDirUnexpectedItems { items, .. }) =
            StartupError::find(&error)
        else {
            return Err(error);
        };
        // The flag answers the first refusal; a later one asks again.
        let action = agreed.take().or_else(|| {
            interactive
                .then(|| crate::startup_repair::ask(refusal))
                .flatten()
        });
        let Some(action) = action else {
            return Err(error);
        };
        crate::startup_repair::apply(&args.data_dir, action, items)?;
    }
}

pub async fn run(args: Args) -> Result<i32> {
    // Reject redirected input before claiming or even starting a host.
    if requires_terminal(&args.command) {
        attach::require_terminal()?;
    }
    let mut client = LocalClient::connect(&args.data_dir, &args.helper, args.helper_sha256).await?;
    let stop = matches!(&args.command, Command::Request(LocalApiRequest::Stop {}));
    let result = match args.command {
        Command::Automation(command) => crate::automation::run(&client, command).await,
        command => run_connected(&mut client, command).await.map(|()| 0),
    };
    if !stop {
        // Disconnect releases the controller slot, not the host's terminal.
        let _ = client.disconnect().await;
    }
    result
}

fn requires_terminal(command: &Command) -> bool {
    matches!(command, Command::Attach { .. })
}

async fn run_connected(client: &mut LocalClient, command: Command) -> Result<()> {
    match command {
        Command::Serve => unreachable!("serve returned before connecting"),
        Command::Network(command) => crate::remote_command::run(client, command).await,
        Command::Power(request) => {
            let changing = matches!(request, shellfox_service::power::PowerRequest::Set { .. });
            let report = match request {
                shellfox_service::power::PowerRequest::Status {} => client.power_status().await?,
                shellfox_service::power::PowerRequest::Set { active } => {
                    client.set_power(active).await?
                }
            };
            print_json(&report)?;
            if changing && (report.pending || report.error.is_some()) {
                bail!(
                    "Local host keep-awake change is not confirmed; inspect the returned report and retry OFF if release failed."
                );
            }
            Ok(())
        }
        Command::Automation(_) => unreachable!("automation returned before metadata routing"),
        Command::DesktopLaunch(intent) => print_json(
            &client
                .launch_existing(
                    intent,
                    shellfox_service::desktop_launch::LaunchRequestKind::Fresh,
                )
                .await?,
        ),
        Command::Sessions => {
            let snapshot = snapshot(client).await?;
            print_json(&snapshot.sessions)
        }
        Command::Tabs(session) => {
            let snapshot = snapshot(client).await?;
            let tabs: Vec<_> = if let Some(id) = session {
                snapshot
                    .sessions
                    .iter()
                    .find(|session| session.id == id)
                    .context("Session not found.")?
                    .tabs
                    .iter()
                    .collect()
            } else {
                snapshot
                    .sessions
                    .iter()
                    .flat_map(|session| &session.tabs)
                    .collect()
            };
            print_json(&tabs)
        }
        Command::Request(request) => {
            let settings = matches!(&request, LocalApiRequest::Settings { .. });
            let stop = matches!(&request, LocalApiRequest::Stop {});
            match client.execute(request).await? {
                LocalApiResponse::Done {} if stop => {
                    print_json(&serde_json::json!({ "stopped": true }))
                }
                LocalApiResponse::Settings(value) if settings => print_json(&value),
                LocalApiResponse::Snapshot(value) if !settings && !stop => print_json(&value),
                _ => bail!("Unexpected service response to metadata command."),
            }
        }
        Command::Attach { tab, takeover } => attach::run(client, tab, takeover).await,
    }
}

async fn snapshot(client: &mut LocalClient) -> Result<Snapshot> {
    match client.execute(LocalApiRequest::Snapshot {}).await? {
        LocalApiResponse::Snapshot(snapshot) => Ok(snapshot),
        _ => bail!("Unexpected service snapshot response."),
    }
}

pub(crate) fn print_json(value: &impl Serialize) -> Result<()> {
    crate::output::print_value(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_attach_is_guarded_before_connection_and_serve_is_not() {
        assert!(requires_terminal(&Command::Attach {
            tab: shellfox_core::TabId::new(),
            takeover: false
        }));
        assert!(!requires_terminal(&Command::Serve));
    }
}
