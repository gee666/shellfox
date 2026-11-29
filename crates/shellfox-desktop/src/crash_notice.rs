//! The notice of a UI that its host relaunched after a crash.
use gpui::{App, Global};
use std::path::Path;

/// About the report the host passed with `--crash-report`, until a window shows it.
pub(crate) struct CrashNotice(String);
impl Global for CrashNotice {}

impl CrashNotice {
    pub fn new(report: &Path) -> Self {
        Self(text(
            report,
            shellfox_service::crash_report::is_gpu_failure(report),
        ))
    }
}

fn text(report: &Path, gpu: bool) -> String {
    let cause = if gpu {
        "The GPU driver reset and Shellfox restarted."
    } else {
        "Shellfox closed unexpectedly."
    };
    format!("{cause} The crash report is in {}.", report.display())
}

/// The notice for the first window that opens; later windows don't repeat it.
pub(crate) fn take(cx: &mut App) -> Option<String> {
    let text = cx.try_global::<CrashNotice>()?.0.clone();
    cx.remove_global::<CrashNotice>();
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_cause_and_the_report() {
        let report = Path::new("crash.json");
        assert_eq!(
            text(report, true),
            "The GPU driver reset and Shellfox restarted. The crash report is in crash.json."
        );
        assert!(text(report, false).starts_with("Shellfox closed unexpectedly."));
    }
}
