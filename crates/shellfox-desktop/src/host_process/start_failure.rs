//! A failed host start: parsed from the host's line, then shared with every window.
use shellfox_service::startup_error::StartupError;
use std::path::Path;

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
