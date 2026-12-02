//! Native startup errors, shown before any window exists.

use shellfox_service::startup_error::StartupError;

/// What went wrong and what to do. Nothing when the user chose Quit.
pub(crate) fn startup(error: &anyhow::Error) {
    if let Some(text) = startup_text(error) {
        crate::native_dialog::alert(&text);
    }
}

fn startup_text(error: &anyhow::Error) -> Option<String> {
    if error
        .chain()
        .any(|cause| cause.is::<crate::data_repair::Declined>())
    {
        return None;
    }
    let other = error
        .chain()
        .any(|cause| cause.is::<shellfox_service::local::OtherBuildRunning>());
    let typed = match StartupError::find(error) {
        Some(typed) => typed.clone(),
        None if other => StartupError::OtherVersionRunning,
        None => StartupError::Internal {
            detail: shellfox_service::startup_error::detail(error),
            logs: shellfox_service::crash_report::installed_logs_dir()
                .map(ToOwned::to_owned)
                .unwrap_or_default(),
        },
    };
    Some(format!("{}\n\n{}", typed.message(), typed.advice()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_typed_error_says_what_and_what_to_do_and_quit_says_nothing() {
        let error = anyhow::Error::new(StartupError::HostAlreadyRunning { root: "/d".into() })
            .context("Host startup ended.");
        let text = startup_text(&error).unwrap();
        assert!(text.starts_with("Another Shellfox host already uses /d.\n\n"));
        assert_eq!(
            startup_text(&anyhow::Error::new(crate::data_repair::Declined)),
            None
        );
        let other = anyhow::Error::new(shellfox_service::local::OtherBuildRunning);
        assert!(
            startup_text(&other)
                .unwrap()
                .starts_with("A different Shellfox version is still running.")
        );
    }
}
