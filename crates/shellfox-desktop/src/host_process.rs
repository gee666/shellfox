//! The UI is a client of a separate host process, `shellfox-cli --desktop-host`
//! (see shellfox-cli/src/desktop_host.rs), so a UI crash leaves every shell
//! running. The host relaunches a crashed UI; later launches reattach.
use crate::host_client::HostEndpointConfig;
use anyhow::{Context, Result, bail};
use shellfox_service::{
    desktop_launch::{DesktopLaunchReply, DesktopLaunchRequest, LaunchOwnerFence, LaunchRouteInfo},
    local::{LocalBootstrap, LocalClient, OtherBuildRunning},
    startup_error::StartupError,
};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tokio::sync::watch;

const READY_TIMEOUT: Duration = Duration::from_secs(60);
const OWNER_MARKER: &str = "desktop-host-owner";

pub(crate) struct Running {
    pub client: LocalClient,
    pub route: LaunchRouteInfo,
}

/// The data directory's host, if one answers. None when no host answers.
/// A live host of another build is an error. While another process's window
/// is registered its host is up, so a miss is retried for up to
/// `WINDOW_HOST_WAIT` instead of starting a competing host.
pub(crate) fn find_running(
    runtime: &tokio::runtime::Runtime,
    config: &HostEndpointConfig,
) -> Result<Option<Running>> {
    let deadline = Instant::now() + WINDOW_HOST_WAIT;
    let mut missed = false;
    loop {
        match runtime.block_on(discover(config)) {
            Ok((client, route)) => return Ok(Some(Running { client, route })),
            Err(error) if error.is::<OtherBuildRunning>() => return Err(error),
            Err(error) if crate::launch_lock::window_alive(&config.data_dir) => {
                if !missed {
                    eprintln!("The open window's host did not answer yet: {error:#}");
                    missed = true;
                }
                if Instant::now() >= deadline {
                    eprintln!("The open window's host still does not answer; starting one");
                    return Ok(None);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(_) => return Ok(None),
        }
    }
}
const WINDOW_HOST_WAIT: Duration = Duration::from_secs(10);

/// Starts a host on its own thread, so the UI can initialize meanwhile. A host
/// started by a concurrent launch wins the directory lock; ours then exits and
/// the route names the winner. With `ask`, a data folder refused for
/// unexpected items is repaired as the user chooses and the start resumes.
pub(crate) fn start_in_background(
    relaunch_args: Vec<OsString>,
    application_args: Vec<OsString>,
    config: HostEndpointConfig,
    ask: bool,
) -> Result<Route> {
    let (sender, route) = watch::channel(None);
    std::thread::Builder::new()
        .name("shellfox-host-start".into())
        .spawn(move || {
            let found = (|| {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                let executable = std::env::current_exe()?;
                let (client, info, started) = start_and_discover(
                    &runtime,
                    &executable,
                    &relaunch_args,
                    &application_args,
                    &config,
                    ask,
                )?;
                let _ = runtime.block_on(client.disconnect());
                anyhow::Ok(HostRoute { info, started })
            })();
            let _ = sender.send(Some(found.map_err(|error| StartFailure::new(&error))));
        })?;
    Ok(Route(route))
}

fn start_and_discover(
    runtime: &tokio::runtime::Runtime,
    executable: &Path,
    relaunch_args: &[OsString],
    application_args: &[OsString],
    config: &HostEndpointConfig,
    ask: bool,
) -> Result<(LocalClient, LaunchRouteInfo, bool)> {
    let mut deadline = Instant::now() + Duration::from_secs(30);
    loop {
        // A host that lost the directory to a concurrent launch's host exits:
        // that host answers soon, or a stopping one releases the directory.
        let soon = (Instant::now() + Duration::from_secs(3)).min(deadline);
        let (started, patience, failed) =
            match start(executable, relaunch_args, application_args, config) {
                Ok(()) => (true, deadline, None),
                Err(StartError::Permanent(error)) => return Err(error),
                Err(StartError::Exited) => (false, soon, None),
                Err(StartError::Failed(error)) => {
                    // The refusal comes before the host takes the directory,
                    // so no concurrent host can be the reason for it.
                    if ask && crate::data_repair::resolve(&error, &config.data_dir)? {
                        // The user's time at the dialog is not start time.
                        deadline = Instant::now() + Duration::from_secs(30);
                        continue;
                    }
                    let until = discovery_deadline(&error, soon, deadline);
                    (false, until, Some(error))
                }
            };
        loop {
            match runtime.block_on(discover(config)) {
                Ok((client, route)) => return Ok((client, route, started)),
                Err(error) if Instant::now() >= deadline => {
                    if started {
                        // Never leave a host that this UI cannot reach.
                        stop_started(Duration::from_secs(10));
                    }
                    return Err(
                        failed.unwrap_or_else(|| error.context("The Shellfox host did not answer"))
                    );
                }
                Err(_) if Instant::now() >= patience => match failed {
                    // No other host took over: the failure was this host's own.
                    Some(error) => return Err(error),
                    None => break,
                },
                Err(_) => std::thread::sleep(Duration::from_millis(100)),
            }
        }
    }
}

/// A host can outlive its window lock. If it owns the directory, give
/// discovery the full startup budget before reporting a competing host.
fn discovery_deadline(error: &anyhow::Error, soon: Instant, deadline: Instant) -> Instant {
    match StartupError::find(error) {
        Some(StartupError::HostAlreadyRunning { .. }) => deadline,
        _ => soon,
    }
}

/// Whether a host still answers on this data directory, asked a few times.
pub(crate) async fn serving(config: &HostEndpointConfig) -> bool {
    for attempt in 0..3 {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        if let Ok((client, _)) = discover(config).await {
            let _ = client.disconnect().await;
            return true;
        }
    }
    false
}

async fn discover(config: &HostEndpointConfig) -> Result<(LocalClient, LaunchRouteInfo)> {
    let client =
        LocalClient::connect(&config.data_dir, &config.helper, config.helper_sha256).await?;
    let DesktopLaunchReply::Route(route) =
        client.request(&DesktopLaunchRequest::Discover {}).await?
    else {
        bail!("The host returned an invalid desktop discovery response.");
    };
    Ok((client, route))
}

enum StartError {
    /// Retrying cannot help: no CLI, or it cannot be spawned.
    Permanent(anyhow::Error),
    /// The host exited silently. Discovery finds a concurrent launch's host.
    Exited,
    /// The host reported a startup error. Losing the directory to a concurrent
    /// host fails this way too, in whatever step it lost, so the error stands
    /// only if no other host answers.
    Failed(anyhow::Error),
}

/// Starts the host and waits until its local API admits clients.
fn start(
    executable: &Path,
    relaunch_args: &[OsString],
    application_args: &[OsString],
    config: &HostEndpointConfig,
) -> Result<(), StartError> {
    let cli = cli_beside(executable).map_err(StartError::Permanent)?;
    let mut arguments = vec![
        LocalBootstrap::DESKTOP_HOST_FLAG.into(),
        executable.as_os_str().to_owned(),
    ];
    arguments.push(relaunch_args.len().to_string().into());
    arguments.extend(relaunch_args.iter().cloned());
    arguments.extend([
        "--data-dir".into(),
        config.data_dir.clone().into_os_string(),
    ]);
    arguments.extend(["--helper".into(), config.helper.clone().into_os_string()]);
    arguments.extend(["--helper-sha256".into(), hex(&config.helper_sha256).into()]);
    arguments.extend(application_args.iter().cloned());
    let output = match platform::scope(&cli, &arguments) {
        Some(mut command) => spawn(&mut command).ok().flatten(),
        None => None,
    };
    let output = match output {
        Some(line) => line,
        // No systemd user manager or no job breakaway: the wrapper failed before the host ran.
        None => spawn(&mut platform::direct(&cli, &arguments))
            .map_err(StartError::Permanent)?
            .ok_or(StartError::Exited)?,
    };
    if output == LocalBootstrap::DESKTOP_HOST_READY {
        return Ok(());
    }
    Err(StartError::Failed(failed(&output, &config.data_dir)))
}

/// Returns the host's first stdout line, or None if it printed nothing.
fn spawn(command: &mut Command) -> Result<Option<String>> {
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // Released hosts outlive this UI and any terminal it was started from.
        .stderr(if cfg!(debug_assertions) {
            Stdio::inherit()
        } else {
            Stdio::null()
        });
    let mut child = command.spawn().context("Start the Shellfox host")?;
    let stdout = child.stdout.take().context("Host output missing")?;
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let _ = sender.send(BufReader::new(stdout).read_line(&mut line).map(|_| line));
    });
    let line = match receiver.recv_timeout(READY_TIMEOUT) {
        Ok(line) => line?.trim_end().to_owned(),
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            bail!("The Shellfox host did not become ready in time");
        }
    };
    if line == LocalBootstrap::DESKTOP_HOST_READY {
        let stdin = child.stdin.take().context("Host input missing")?;
        // Not waited here: the host outlives this UI by design.
        started::keep(stdin, child);
        return Ok(Some(line));
    }
    let _ = child.wait();
    Ok((!line.is_empty()).then_some(line))
}

/// Remembers which host a desktop UI started, so a UI that reattaches after a
/// crash also stops it on Quit. A headless `host run` host never matches.
pub(crate) fn record_owner(desktop_dir: &Path, owner: LaunchOwnerFence) -> Result<()> {
    let mut pending = tempfile::NamedTempFile::new_in(desktop_dir)?;
    pending.write_all(owner.to_string().as_bytes())?;
    pending.persist(desktop_dir.join(OWNER_MARKER))?;
    Ok(())
}
pub(crate) fn recorded_owner(desktop_dir: &Path) -> Option<LaunchOwnerFence> {
    std::fs::read_to_string(desktop_dir.join(OWNER_MARKER))
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// The build stamp a host from this build reports.
pub(crate) fn expected_build() -> u64 {
    shellfox_service::desktop_launch::build_stamp(env!("SHELLFOX_BUILD_ID"))
}

/// Packages keep the CLI in bin/ (Windows) or beside the desktop binary.
pub(crate) fn cli_path() -> Result<PathBuf> {
    cli_beside(&std::env::current_exe()?)
}
fn cli_beside(executable: &Path) -> Result<PathBuf> {
    let directory = executable
        .parent()
        .context("Missing Shellfox executable directory")?;
    let name = if cfg!(windows) {
        "shellfox-cli.exe"
    } else {
        "shellfox-cli"
    };
    [directory.join("bin").join(name), directory.join(name)]
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            StartupError::InstallBroken {
                path: directory.join(name),
                detail: "the Shellfox command line tool is missing".into(),
            }
            .into()
        })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

mod platform;
mod route;
pub(crate) use route::{HostRoute, Route};
use route::{StartFailure, failed};
mod started;
use started::stop_started;
pub(crate) use started::{
    announce_quit, kill_started, quit_announced, started_host, wait_started_exit,
};

#[cfg(test)]
mod tests;
