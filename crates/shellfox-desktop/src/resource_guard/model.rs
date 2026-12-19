//! What the resource guard indicator shows, apart from how it is drawn.
use shellfox_core::TabId;
use shellfox_service::resource_guard::{GuardLogLine, GuardResource, Level, ResourceGuardStatus};

/// Log lines shown in the popover.
pub(super) const LOG_LINES: usize = 15;

/// The local host's guard status in one window. Polls only while enabled.
#[derive(Default)]
pub(crate) struct GuardUi {
    enabled: bool,
    status: Option<ResourceGuardStatus>,
    pub open: bool,
    pub task: Option<gpui::Task<()>>,
    /// Where the indicator was painted, for the popover.
    pub anchor: std::rc::Rc<std::cell::Cell<Option<gpui::Bounds<gpui::Pixels>>>>,
}
impl GuardUi {
    /// Follows the setting. True when it changed; polling starts then if enabled.
    pub fn set_enabled(&mut self, enabled: bool) -> bool {
        if self.enabled == enabled {
            return false;
        }
        self.enabled = enabled;
        if !enabled {
            self.task = None;
            self.status = None;
            self.open = false;
        }
        true
    }
    /// A polled status. True when the view changed.
    pub fn accept(&mut self, status: ResourceGuardStatus) -> bool {
        if !self.enabled || self.status.as_ref() == Some(&status) {
            return false;
        }
        self.status = Some(status);
        true
    }
    /// The status to show; none while the guard is off on either side.
    pub fn shown(&self) -> Option<&ResourceGuardStatus> {
        self.status.as_ref().filter(|status| status.enabled)
    }
    /// The message held back for `tab` while its user is typing.
    pub fn held(&self, tab: TabId) -> Option<&str> {
        self.shown()?
            .held
            .iter()
            .find(|notice| notice.tab_id == tab)
            .map(|notice| notice.text.as_str())
    }
}

/// How full a resource is, in whole percent.
pub(super) fn used_percent(resource: &GuardResource) -> u64 {
    if resource.total == 0 {
        return 0;
    }
    let used = u128::from(resource.total.saturating_sub(resource.free));
    let total = u128::from(resource.total);
    ((used * 100 + total / 2) / total) as u64
}

/// The fullest resource at the worst level.
fn worst(status: &ResourceGuardStatus) -> Option<&GuardResource> {
    status
        .resources
        .iter()
        .max_by_key(|resource| (resource.level, used_percent(resource)))
}

/// "Memory 91%" while anything is above normal.
pub(super) fn summary(status: &ResourceGuardStatus) -> Option<String> {
    worst(status)
        .filter(|resource| resource.level != Level::Normal)
        .map(|resource| format!("{} {}%", resource.label, used_percent(resource)))
}

pub(super) fn capacity(resource: &GuardResource) -> String {
    format!(
        "{} free of {}",
        shellfox_core::format_size(resource.free),
        shellfox_core::format_size(resource.total)
    )
}

/// The newest lines, oldest first, with their time in `zone`.
pub(super) fn recent_log<Z: chrono::TimeZone>(
    log: &[GuardLogLine],
    zone: &Z,
) -> Vec<(String, String)>
where
    Z::Offset: std::fmt::Display,
{
    log[log.len().saturating_sub(LOG_LINES)..]
        .iter()
        .map(|line| {
            let time = chrono::DateTime::parse_from_rfc3339(&line.at).map_or_else(
                |_| line.at.clone(),
                |at| at.with_timezone(zone).format("%H:%M:%S").to_string(),
            );
            (time, line.text.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use shellfox_service::resource_guard::HeldNotice;

    fn resource(label: &str, level: Level, free: u64, total: u64) -> GuardResource {
        GuardResource {
            label: label.into(),
            level,
            free,
            total,
        }
    }
    fn status(resources: Vec<GuardResource>) -> ResourceGuardStatus {
        ResourceGuardStatus {
            enabled: true,
            resources,
            ..Default::default()
        }
    }

    #[test]
    fn used_percent_rounds_and_survives_an_empty_total() {
        assert_eq!(used_percent(&resource("Memory", Level::Warn, 9, 100)), 91);
        assert_eq!(used_percent(&resource("Memory", Level::Warn, 5, 1000)), 100);
        assert_eq!(used_percent(&resource("Memory", Level::Warn, 0, 0)), 0);
        assert_eq!(
            used_percent(&resource("Disk", Level::Normal, u64::MAX, u64::MAX)),
            0
        );
    }

    #[test]
    fn the_summary_names_the_fullest_resource_at_the_worst_level() {
        let normal = status(vec![resource("Memory", Level::Normal, 10, 100)]);
        assert_eq!(summary(&normal), None);
        assert_eq!(normal.level(), Level::Normal);
        let mixed = status(vec![
            resource("Memory", Level::Warn, 9, 100),
            resource("Disk C:\\", Level::Critical, 30, 100),
            resource("WSL memory", Level::Critical, 20, 100),
        ]);
        assert_eq!(summary(&mixed).as_deref(), Some("WSL memory 80%"));
        assert_eq!(summary(&status(vec![])), None);
    }

    #[test]
    fn polling_starts_once_and_turning_off_clears_the_view() {
        let mut ui = GuardUi::default();
        assert!(!ui.accept(status(vec![])), "nothing is kept while off");
        assert!(!ui.set_enabled(false), "off by default");
        assert!(ui.set_enabled(true));
        assert!(!ui.set_enabled(true), "an enabled guard is polled once");
        assert!(ui.accept(status(vec![])));
        assert!(!ui.accept(status(vec![])));
        assert!(ui.shown().is_some());
        ui.open = true;
        assert!(ui.set_enabled(false));
        assert!(ui.shown().is_none() && !ui.open && ui.task.is_none());
        assert!(ui.set_enabled(true), "turning it back on polls again");
    }

    #[test]
    fn a_host_side_disabled_guard_shows_nothing() {
        let mut ui = GuardUi::default();
        ui.set_enabled(true);
        ui.accept(ResourceGuardStatus::default());
        assert!(ui.shown().is_none());
    }

    #[test]
    fn held_messages_belong_to_their_tab() {
        let (held, other) = (TabId::new(), TabId::new());
        let mut ui = GuardUi::default();
        ui.set_enabled(true);
        let mut polled = status(vec![]);
        polled.held.push(HeldNotice {
            tab_id: held,
            text: "Memory is at 91%".into(),
        });
        ui.accept(polled);
        assert_eq!(ui.held(held), Some("Memory is at 91%"));
        assert_eq!(ui.held(other), None);
        ui.set_enabled(false);
        assert_eq!(ui.held(held), None);
    }

    #[test]
    fn the_log_keeps_the_newest_lines_in_order_with_their_local_time() {
        let log: Vec<_> = (0..20)
            .map(|index| GuardLogLine {
                at: format!("2025-01-02T03:04:{index:02}Z"),
                text: format!("line {index}"),
            })
            .collect();
        let zone = chrono::FixedOffset::east_opt(2 * 3600).unwrap();
        let shown = recent_log(&log, &zone);
        assert_eq!(shown.len(), LOG_LINES);
        assert_eq!(shown[0], ("05:04:05".into(), "line 5".into()));
        assert_eq!(shown[14], ("05:04:19".into(), "line 19".into()));
        let odd = [GuardLogLine {
            at: "soon".into(),
            text: "x".into(),
        }];
        assert_eq!(recent_log(&odd, &zone)[0].0, "soon");
    }
}
