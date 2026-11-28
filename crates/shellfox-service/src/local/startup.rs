//! Names the startup error of a host start whose failure has no typed cause yet.
use super::{boot::RemoteInitializationFailure, OccupiedOwnerError, OtherBuildRunning};
use crate::startup_error::StartupError;
use std::path::Path;

fn cause<T: std::error::Error + Send + Sync + 'static>(error: &anyhow::Error) -> Option<&T> {
    error.chain().find_map(|cause| cause.downcast_ref::<T>())
}

pub(super) fn classify(error: anyhow::Error, data: &Path) -> anyhow::Error {
    StartupError::tag(error, |error| {
        // The owner thread's failure keeps its own typed cause, such as storage.
        if let Some(typed) = cause::<crate::owner::StartupFailure>(error)
            .and_then(|failure| StartupError::find(&failure.cause))
        {
            typed.clone()
        } else if let Some(occupied) = cause::<OccupiedOwnerError>(error) {
            StartupError::HostAlreadyRunning {
                root: occupied.directory().to_owned(),
            }
        } else if cause::<OtherBuildRunning>(error).is_some() {
            StartupError::OtherVersionRunning
        } else if let Some(remote) = cause::<RemoteInitializationFailure>(error) {
            StartupError::RemoteFailed {
                detail: remote.0.message.clone(),
            }
        } else {
            StartupError::Internal {
                detail: crate::startup_error::detail(error),
                logs: crate::crash_report::logs_dir(data),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_untyped_failure_is_internal_with_the_logs_beside_the_data() {
        let data = Path::new("/data/host");
        let error = classify(anyhow::anyhow!("boom"), data);
        assert_eq!(
            StartupError::find(&error),
            Some(&StartupError::Internal {
                detail: "boom".into(),
                logs: crate::crash_report::logs_dir(data),
            })
        );
        let typed = classify(StartupError::OtherVersionRunning.into(), data);
        assert_eq!(
            StartupError::find(&typed),
            Some(&StartupError::OtherVersionRunning)
        );
    }
}
