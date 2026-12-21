//! The resource guard's YAML config. The host watches memory and disk with it,
//! warns agents in Shellfox terminals and kills their least important process.
use crate::resource_guard_size::Threshold;
use serde::{Deserialize, Serialize};

/// The config Shellfox ships, shown in Settings and restored by "Reset to defaults".
pub const DEFAULT_RESOURCE_GUARD_YAML: &str = include_str!("../resources/resource-guard.yaml");
pub const MAX_RESOURCE_GUARD_YAML: usize = 64 * 1024;
pub(crate) const PLACEHOLDERS: [&str; 6] =
    ["resource", "used_pct", "free", "process", "pid", "freed"];

/// Whether the guard runs, and its YAML. `None` keeps the shipped default.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ResourceGuardSettings {
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<String>,
}
impl ResourceGuardSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
    pub fn yaml(&self) -> &str {
        self.config
            .as_deref()
            .unwrap_or(DEFAULT_RESOURCE_GUARD_YAML)
    }
    /// The parsed config. Saved settings were validated, so this fails only for
    /// a store written by hand.
    pub fn parsed(&self) -> Result<ResourceGuardConfig, GuardConfigError> {
        ResourceGuardConfig::parse(self.yaml())
    }
}

/// A config problem, with the YAML line when it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuardConfigError {
    pub line: Option<usize>,
    pub message: String,
}
impl std::fmt::Display for GuardConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.line {
            Some(line) => write!(f, "Line {line}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceGuardConfig {
    pub check_interval_seconds: u32,
    pub memory: MemoryLimits,
    pub disk: DiskLimits,
    pub wsl: WslLimits,
    pub containers: ContainerLimits,
    pub messages: GuardMessages,
    pub kill: KillPolicy,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MemoryLimits {
    pub warn_below_available: Threshold,
    pub kill_below_available: Threshold,
    pub min_available: Option<Threshold>,
    pub clear_above_available: Threshold,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiskLimits {
    pub paths: DiskPaths,
    pub warn_below_free: Threshold,
    /// 0 turns the shrink-rate warning off.
    pub warn_minutes_to_full: u32,
    pub kill_below_free: Threshold,
    pub clear_above_free: Threshold,
}
/// `auto`, or a list of paths that may include `auto`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiskPaths {
    pub auto: bool,
    pub paths: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WslLimits {
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContainerLimits {
    pub enabled: bool,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GuardMessages {
    pub prefix: String,
    pub hold_while_user_typing: bool,
    /// Retired: agents now hear each level once. Accepted so configs saved
    /// by older versions still load.
    #[serde(rename = "repeat_after_minutes")]
    pub(crate) retired_repeat_after_minutes: Option<serde::de::IgnoredAny>,
    pub warn: String,
    pub killed: String,
    pub clear: String,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct KillPolicy {
    pub enabled: bool,
    pub never: Vec<String>,
    pub first: Vec<String>,
    pub later: Vec<String>,
    pub unknown: UnknownProcesses,
    pub growth_window_seconds: u32,
    pub wait_after_kill_seconds: u32,
}
/// Where processes no list names go.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UnknownProcesses {
    First,
    Later,
    Never,
}

/// Available or free bytes below `critical` kill, below `warn` warn, and the
/// level returns to normal at `clear` or above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bands {
    pub critical: u64,
    pub warn: u64,
    pub clear: u64,
}
impl Bands {
    fn new(critical: u64, warn: u64, clear: u64) -> Self {
        let warn = warn.max(critical);
        Self {
            critical,
            warn,
            clear: clear.max(warn),
        }
    }
}
impl MemoryLimits {
    pub fn bands(&self, total: u64) -> Bands {
        let floor = self.min_available.map_or(0, |min| min.bytes(total));
        Bands::new(
            self.kill_below_available.bytes(total).max(floor),
            self.warn_below_available.bytes(total),
            self.clear_above_available.bytes(total),
        )
    }
}
impl DiskLimits {
    pub fn bands(&self, total: u64) -> Bands {
        Bands::new(
            self.kill_below_free.bytes(total),
            self.warn_below_free.bytes(total),
            self.clear_above_free.bytes(total),
        )
    }
}
impl GuardMessages {
    /// `template` with its placeholders filled, on one line.
    pub fn fill(template: &str, values: &[(&str, String)]) -> String {
        let mut text = template.to_owned();
        for (name, value) in values {
            text = text.replace(&format!("{{{name}}}"), value);
        }
        one_line(&text)
    }
    /// What is typed into a terminal: the prefix, then the messages.
    pub fn line(&self, messages: &[String]) -> String {
        one_line(&format!("{} {}", self.prefix, messages.join(" ")))
    }
}

fn one_line(text: &str) -> String {
    text.trim()
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

impl ResourceGuardConfig {
    pub fn parse(text: &str) -> Result<Self, GuardConfigError> {
        if text.len() > MAX_RESOURCE_GUARD_YAML {
            return Err(GuardConfigError {
                line: None,
                message: "The config is larger than 64 KB.".into(),
            });
        }
        let config: Self = if text.trim().is_empty() {
            Self::default()
        } else {
            yaml_serde::from_str(text).map_err(|error| GuardConfigError {
                line: error.location().map(|location| location.line()),
                message: yaml_message(&error.to_string()),
            })?
        };
        crate::resource_guard_check::validate(&config).map_err(|(field, message)| {
            GuardConfigError {
                line: crate::resource_guard_check::line_of(text, field),
                message: format!("{field}: {message}"),
            }
        })?;
        Ok(config)
    }
}
/// YAML errors end with "at line N column M", which the line already says.
fn yaml_message(text: &str) -> String {
    let text = text.split(" at line ").next().unwrap_or(text);
    format!("{}.", text.trim_end_matches('.'))
}
