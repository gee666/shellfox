//! The UI is a client of a separate host process, `shellfox-cli --desktop-host`
//! (see shellfox-cli/src/desktop_host.rs), so a UI crash leaves every shell
//! running. The host relaunches a crashed UI; later launches reattach.
use crate::host_client::HostEndpointConfig;
use anyhow::{Context, Result, bail};
use shellfox_service::{
    desktop_launch::{DesktopLaunchReply, DesktopLaunchRequest, LaunchOwnerFence, LaunchRouteInfo},
    local::{LocalBootstrap, LocalClient, OtherBuildRunning},
    startup_error::{RepairAction, StartupError},
};
use std::{
    ffi::OsString,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::watch;

/// The host this UI started. Its stdin stays open for this process's life.
static STARTED: Mutex<Option<Started>> = Mutex::new(None);
struct Started {
    stdin: ChildStdin,
    child: std::process::Child,
}
const READY_TIMEOUT: Duration = Duration::from_secs(60);
static QUITTING: AtomicBool = AtomicBool::new(false);
const OWNER_MARKER: &str = "desktop-host-owner";

pub(crate) struct Running {
    pub client: LocalClient,
    pub route: LaunchRouteInfo,
}

/// The host as the startup thread found it once it answered.
#[derive(Clone, Copy)]
pub(crate) struct HostRoute {
    pub info: LaunchRouteInfo,
    /// This UI started the host, so its Quit stops it.
    pub started: bool,
}
/// Becomes known once the host answers. Windows wait on it before attaching.
#[derive(Clone)]
pub(crate) struct Route(watch::Receiver<Option<Result<HostRoute, StartFailure>>>);
/// A failed host start as every waiting window sees it, typed cause kept.
#[derive(Clone)]
struct StartFailure {
    text: String,
    startup: Option<StartupError>,
    declined: bool,
}
impl StartFailure {
    fn new(error: &anyhow::Error) -> Self {
        Self {
            text: format!("{error:#}"),
            startup: StartupError::find(error).cloned(),
            declined: error.is::<crate::data_repair::Declined>(),
        }
    }
    fn error(self) -> anyhow::Error {
        match (self.declined, self.startup) {
            (true, _) => crate::data_repair::Declined.into(),
            (false, Some(startup)) => anyhow::Error::new(startup).context(self.text),
            (false, None) => anyhow::Error::msg(self.text),
        }
    }
}
impl Route {
    pub fn known(route: HostRoute) -> Self {
        Self(watch::channel(Some(Ok(route))).1)
    }
    pub async fn get(&self) -> Result<HostRoute> {
        let mut route = self.0.clone();
        let known = route
            .wait_for(Option::is_some)
            .await
            .map_err(|_| anyhow::anyhow!("Host startup ended."))?;
        known
            .clone()
            .context("Host route missing")?
            .map_err(StartFailure::error)
    }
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
    let mut repair = None;
    loop {
        // A host that lost the directory to a concurrent launch's host exits:
        // that host answers soon, or a stopping one releases the directory.
        let soon = (Instant::now() + Duration::from_secs(3)).min(deadline);
        let (started, patience, failed) = match start(
            executable,
            relaunch_args,
            application_args,
            config,
            repair.take(),
        ) {
            Ok(()) => (true, deadline, None),
            Err(StartError::Permanent(error)) => return Err(error),
            Err(StartError::Exited) => (false, soon, None),
            Err(StartError::Failed(error)) => {
                // The refusal comes before the host takes the directory,
                // so no concurrent host can be the reason for it.
                repair = if ask {
                    crate::data_repair::ask(&error)?
                } else {
                    None
                };
                if repair.is_some() {
                    // The user's time at the dialog is not start time.
                    deadline = Instant::now() + Duration::from_secs(30);
                    continue;
                }
                (false, soon, Some(error))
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
    repair: Option<RepairAction>,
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
    if let Some(action) = repair {
        arguments.push(format!("{}={}", RepairAction::FLAG, action.name()).into());
    }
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

/// The host's typed startup line, or an older host's plain text as `Internal`.
fn failed(output: &str, data_dir: &Path) -> anyhow::Error {
    StartupError::from_line(output)
        .unwrap_or_else(|| StartupError::Internal {
            detail: output.chars().take(1000).collect(),
            logs: shellfox_service::crash_report::logs_dir(data_dir),
        })
        .into()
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
        *STARTED.lock().unwrap_or_else(|error| error.into_inner()) = Some(Started { stdin, child });
        return Ok(Some(line));
    }
    let _ = child.wait();
    Ok((!line.is_empty()).then_some(line))
}

/// Call once this UI's Stop was admitted, and on any other deliberate exit,
/// so the host does not take the UI's exit for a crash and relaunch it.
pub(crate) fn announce_quit() {
    QUITTING.store(true, Ordering::SeqCst);
    if let Some(started) = STARTED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
    {
        let _ = started
            .stdin
            .write_all(&[LocalBootstrap::DESKTOP_HOST_QUIT]);
        let _ = started.stdin.flush();
    }
}

/// This UI is stopping its host, so the host's end is expected.
pub(crate) fn quit_announced() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

/// Whether this UI started the host process it is attached to.
pub(crate) fn started_host() -> bool {
    STARTED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .is_some()
}

/// Waits for the host this UI started to exit. False if it is still running,
/// or if this UI did not start it.
pub(crate) fn wait_started_exit(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        let exited = match STARTED
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_mut()
        {
            Some(started) => !matches!(started.child.try_wait(), Ok(None)),
            None => return false,
        };
        if exited {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Ends a host this UI started but could not reach: no shell can be in it.
fn stop_started(grace: Duration) {
    announce_quit();
    if !wait_started_exit(grace) {
        kill_started();
    }
}

/// Kills a host this UI started: one it could not reach, or a hung one the
/// user chose to restart. No-op for a host this UI didn't start.
pub(crate) fn kill_started() {
    if let Some(started) = STARTED
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .as_mut()
    {
        let _ = started.child.kill();
        let _ = started.child.wait();
    }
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

#[cfg(test)]
mod tests;
