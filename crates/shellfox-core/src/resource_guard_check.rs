//! Defaults, the `paths` field and the checks behind `ResourceGuardConfig::parse`.
use crate::resource_guard::*;
use crate::resource_guard_size::Threshold;
use serde::{de, Deserialize, Deserializer};
use std::cmp::Ordering;

type Check = Result<(), (&'static str, String)>;

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}
// Mirrors resources/resource-guard.yaml; a test keeps them equal.
impl Default for ResourceGuardConfig {
    fn default() -> Self {
        Self {
            check_interval_seconds: 5,
            memory: MemoryLimits::default(),
            disk: DiskLimits::default(),
            wsl: WslLimits::default(),
            containers: ContainerLimits::default(),
            messages: GuardMessages::default(),
            kill: KillPolicy::default(),
        }
    }
}
impl Default for MemoryLimits {
    fn default() -> Self {
        Self {
            warn_below_available: Threshold::Percent(15.0),
            kill_below_available: Threshold::Percent(5.0),
            min_available: Some(Threshold::Bytes(2 << 30)),
            clear_above_available: Threshold::Percent(20.0),
        }
    }
}
impl Default for DiskLimits {
    fn default() -> Self {
        Self {
            paths: DiskPaths {
                auto: true,
                paths: Vec::new(),
            },
            warn_below_free: Threshold::Percent(10.0),
            warn_minutes_to_full: 30,
            kill_below_free: Threshold::Bytes(2 << 30),
            clear_above_free: Threshold::Percent(15.0),
        }
    }
}
impl Default for WslLimits {
    fn default() -> Self {
        Self { enabled: true }
    }
}
impl Default for ContainerLimits {
    fn default() -> Self {
        Self { enabled: true }
    }
}
impl Default for GuardMessages {
    fn default() -> Self {
        Self {
            prefix: "[shellfox resource guard]".into(),
            hold_while_user_typing: true,
            repeat_after_minutes: 10,
            warn: "{resource} is at {used_pct}% ({free} free). Don't start new heavy commands until I report all clear. No reply needed.".into(),
            killed: "I killed your process {process} (pid {pid}, {freed} freed) because {resource} was critical. Don't rerun it until I report all clear. No reply needed.".into(),
            clear: "{resource} is back to normal ({free} free). You can continue. No reply needed.".into(),
        }
    }
}
impl Default for KillPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            never: strings(&["sshd", "shellfox"]),
            first: strings(&[
                "chrome",
                "chromium",
                "msedge",
                "playwright",
                "jest",
                "vitest",
                "pytest",
                "vite",
                "next dev",
                "webpack --watch",
                "tsserver",
                "rust-analyzer",
                "pyright",
            ]),
            later: strings(&[
                "cargo",
                "rustc",
                "tsc",
                "webpack",
                "gcc",
                "clang",
                "msbuild",
                "postgres",
                "mysqld",
                "mariadbd",
                "mongod",
                "redis-server",
            ]),
            unknown: UnknownProcesses::First,
            growth_window_seconds: 120,
            wait_after_kill_seconds: 5,
        }
    }
}

impl<'de> Deserialize<'de> for DiskPaths {
    fn deserialize<D: Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            One(String),
            Many(Vec<String>),
        }
        let items = match Raw::deserialize(de)
            .map_err(|_| de::Error::custom("paths must be auto or a list of folders"))?
        {
            Raw::One(item) => vec![item],
            Raw::Many(items) => items,
        };
        let auto = items.iter().any(|item| item.trim() == "auto");
        Ok(Self {
            auto,
            paths: items
                .into_iter()
                .filter(|item| item.trim() != "auto")
                .collect(),
        })
    }
}

pub(crate) fn validate(config: &ResourceGuardConfig) -> Check {
    range(
        "check_interval_seconds",
        config.check_interval_seconds,
        1,
        3600,
    )?;
    let memory = &config.memory;
    order(
        ("memory.kill_below_available", memory.kill_below_available),
        ("memory.warn_below_available", memory.warn_below_available),
    )?;
    order(
        ("memory.warn_below_available", memory.warn_below_available),
        ("memory.clear_above_available", memory.clear_above_available),
    )?;
    let disk = &config.disk;
    order(
        ("disk.kill_below_free", disk.kill_below_free),
        ("disk.warn_below_free", disk.warn_below_free),
    )?;
    order(
        ("disk.warn_below_free", disk.warn_below_free),
        ("disk.clear_above_free", disk.clear_above_free),
    )?;
    range(
        "disk.warn_minutes_to_full",
        disk.warn_minutes_to_full,
        0,
        1440,
    )?;
    if disk.paths.paths.len() > 32 {
        return Err(("disk.paths", "list at most 32 folders.".into()));
    }
    for path in &disk.paths.paths {
        if path.trim().is_empty() || path.len() > 4096 || path.chars().any(char::is_control) {
            return Err(("disk.paths", format!("\"{path}\" is not a folder path.")));
        }
    }
    let messages = &config.messages;
    line("messages.prefix", &messages.prefix, 200, true)?;
    range(
        "messages.repeat_after_minutes",
        messages.repeat_after_minutes,
        1,
        1440,
    )?;
    template("messages.warn", &messages.warn)?;
    template("messages.killed", &messages.killed)?;
    template("messages.clear", &messages.clear)?;
    let kill = &config.kill;
    patterns("kill.never", &kill.never)?;
    patterns("kill.first", &kill.first)?;
    patterns("kill.later", &kill.later)?;
    range(
        "kill.growth_window_seconds",
        kill.growth_window_seconds,
        10,
        3600,
    )?;
    range(
        "kill.wait_after_kill_seconds",
        kill.wait_after_kill_seconds,
        1,
        600,
    )
}
fn range(field: &'static str, value: u32, min: u32, max: u32) -> Check {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err((field, format!("must be from {min} to {max}.")))
    }
}
/// A lower level's threshold may not sit above the next one's.
fn order(low: (&'static str, Threshold), high: (&'static str, Threshold)) -> Check {
    if low.1.comparable(high.1) == Some(Ordering::Greater) {
        let name = high.0.rsplit('.').next().unwrap_or(high.0);
        return Err((
            low.0,
            format!("{} must not be above {name} ({}).", low.1, high.1),
        ));
    }
    Ok(())
}
fn line(field: &'static str, value: &str, max: usize, empty: bool) -> Check {
    if (!empty && value.trim().is_empty())
        || value.chars().count() > max
        || value.chars().any(char::is_control)
    {
        return Err((
            field,
            format!("must be one line of at most {max} characters."),
        ));
    }
    Ok(())
}
fn template(field: &'static str, value: &str) -> Check {
    line(field, value, 1000, false)?;
    let mut rest = value;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let end = after
            .find('}')
            .ok_or_else(|| (field, "has a { without a closing }.".to_owned()))?;
        let name = &after[..end];
        if !PLACEHOLDERS.contains(&name) {
            return Err((
                field,
                format!(
                    "{{{name}}} is not a placeholder. Use {}.",
                    PLACEHOLDERS.map(|p| format!("{{{p}}}")).join(", ")
                ),
            ));
        }
        rest = &after[end + 1..];
    }
    Ok(())
}
fn patterns(field: &'static str, items: &[String]) -> Check {
    if items.len() > 200 {
        return Err((field, "list at most 200 entries.".into()));
    }
    items
        .iter()
        .try_for_each(|item| line(field, item, 200, false))
}

/// The line of `section.key` (or a top-level `key`) in the YAML, for error messages.
pub(crate) fn line_of(text: &str, field: &str) -> Option<usize> {
    let (section, key) = match field.split_once('.') {
        Some((section, key)) => (Some(section), key),
        None => (None, field),
    };
    let starts = |raw: &str, name: &str| {
        raw.trim_start()
            .strip_prefix(name)
            .is_some_and(|rest| rest.trim_start().starts_with(':'))
    };
    let mut inside = section.is_none();
    for (index, raw) in text.lines().enumerate() {
        let top = !raw.starts_with([' ', '\t']) && !raw.trim().is_empty() && !raw.starts_with('#');
        if let Some(section) = section {
            if top {
                inside = starts(raw, section);
                continue;
            }
        } else if !top {
            continue;
        }
        if inside && starts(raw, key) {
            return Some(index + 1);
        }
    }
    None
}
