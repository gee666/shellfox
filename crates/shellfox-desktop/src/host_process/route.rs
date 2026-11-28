//! What every waiting window learns of the host start: its route, or the
//! failure parsed from the host's startup line with its typed cause kept.
use anyhow::{Context, Result};
use shellfox_service::{desktop_launch::LaunchRouteInfo, startup_error::StartupError};
use std::path::Path;
use tokio::sync::watch;

/// The host as the startup thread found it once it answered.
#[derive(Clone, Copy)]
pub(crate) struct HostRoute {
    pub info: LaunchRouteInfo,
    /// This UI started the host, so its Quit stops it.
    pub started: bool,
}
/// Becomes known once the host answers. Windows wait on it before attaching.
#[derive(Clone)]
pub(crate) struct Route(pub(super) watch::Receiver<Option<Result<HostRoute, StartFailure>>>);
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

/// A failed host start as every waiting window sees it, typed cause kept.
#[derive(Clone)]
pub(super) struct StartFailure {
    text: String,
    startup: Option<StartupError>,
    declined: bool,
}
impl StartFailure {
    pub(super) fn new(error: &anyhow::Error) -> Self {
        Self {
            text: format!("{error:#}"),
            startup: StartupError::find(error).cloned(),
            declined: error.is::<crate::data_repair::Declined>(),
        }
    }
    pub(super) fn error(self) -> anyhow::Error {
        match (self.declined, self.startup) {
            (true, _) => crate::data_repair::Declined.into(),
            (false, Some(startup)) => anyhow::Error::new(startup).context(self.text),
            (false, None) => anyhow::Error::msg(self.text),
        }
    }
}
/// The host's typed startup line, or an older host's plain text as `Internal`.
pub(super) fn failed(output: &str, data_dir: &Path) -> anyhow::Error {
    StartupError::from_line(output)
        .unwrap_or_else(|| StartupError::Internal {
            detail: output.chars().take(1000).collect(),
            logs: shellfox_service::crash_report::logs_dir(data_dir),
        })
        .into()
}
