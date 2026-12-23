//! Version-one global settings shared by desktop and remote clients.
//! Device fonts, layout, swatches and last-used directories do not belong here.
use crate::{
    settings_rules::default_process_rules, validation, EnvVar, Preferences, ProfileId, Result,
    SettingsPatch,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsAdapter {
    WindowsTerminal,
    GnomeTerminal,
    EmbeddedPty,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SettingsShell {
    Pwsh,
    WindowsPowershell,
    Bash,
    LoginShell,
    Wsl,
}
impl SettingsShell {
    pub fn profile_name(self) -> &'static str {
        match self {
            Self::Pwsh => "pwsh",
            Self::WindowsPowershell => "windows-powershell",
            Self::Bash | Self::LoginShell => "login-shell",
            Self::Wsl => "wsl",
        }
    }
}
fn background() -> String {
    "#111016".into()
}
fn history() -> u32 {
    10
}
fn settle() -> f64 {
    24.0
}
fn delete() -> f64 {
    720.0
}
/// Hours a finished terminal upload is kept; 0 keeps it until deleted by hand.
pub const UPLOAD_DELETE_HOURS: u32 = 24;
pub const UPLOAD_DELETE_HOURS_MAX: u32 = 30 * 24;
fn upload_delete() -> u32 {
    UPLOAD_DELETE_HOURS
}
// Omitted at the default in local API replies. The store and the remote wire never carry
// it in settings; see `beta_compatible_json`.
fn is_upload_delete_default(hours: &u32) -> bool {
    *hours == UPLOAD_DELETE_HOURS
}
/// Terminals one host runs at once, and the most that can be set. The service
/// sizes its connection and view caps for the latter.
pub const MAX_TERMINALS: u32 = 64;
pub const MAX_TERMINALS_LIMIT: u32 = 256;
fn max_terminals() -> u32 {
    MAX_TERMINALS
}
fn is_max_terminals_default(count: &u32) -> bool {
    *count == MAX_TERMINALS
}
fn yes() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Settings {
    #[serde(deserialize_with = "crate::settings_validation::version")]
    pub version: u8,
    pub accent_color: String,
    #[serde(default = "background")]
    pub background_color: String,
    pub adapter_id: SettingsAdapter,
    pub shell_id: SettingsShell,
    #[serde(deserialize_with = "required_nullable")]
    pub shell_executable: Option<String>,
    pub process_rules: Vec<crate::SettingsProcessRule>,
    #[serde(
        default = "history",
        deserialize_with = "crate::settings_validation::count"
    )]
    pub history_page_size: u32,
    #[serde(default = "settle")]
    pub session_settle_hours: f64,
    #[serde(default = "delete")]
    pub session_delete_hours: f64,
    #[serde(
        default = "upload_delete",
        deserialize_with = "crate::settings_validation::count",
        skip_serializing_if = "is_upload_delete_default"
    )]
    pub upload_delete_hours: u32,
    #[serde(
        default = "max_terminals",
        deserialize_with = "crate::settings_validation::count",
        skip_serializing_if = "is_max_terminals_default"
    )]
    pub max_terminals: u32,
    #[serde(default = "yes")]
    pub auto_update: bool,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "present_nullable"
    )]
    pub terminal_profile_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "crate::settings_validation::environment")]
    pub terminal_env: Vec<EnvVar>,
    #[serde(
        default,
        skip_serializing_if = "crate::ResourceGuardSettings::is_default"
    )]
    pub resource_guard: crate::ResourceGuardSettings,
}
fn required_nullable<'de, D: serde::Deserializer<'de>>(
    de: D,
) -> std::result::Result<Option<String>, D::Error> {
    Option::deserialize(de)
}
pub(crate) fn present_nullable<'de, D, T>(de: D) -> std::result::Result<Option<Option<T>>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(de).map(Some)
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            version: 1,
            accent_color: "#ec4899".into(),
            background_color: background(),
            adapter_id: if cfg!(target_os = "linux") {
                SettingsAdapter::GnomeTerminal
            } else {
                SettingsAdapter::WindowsTerminal
            },
            shell_id: if cfg!(target_os = "linux") {
                SettingsShell::Bash
            } else {
                SettingsShell::Pwsh
            },
            shell_executable: None,
            terminal_profile_id: None,
            terminal_env: vec![],
            process_rules: default_process_rules(),
            history_page_size: history(),
            session_settle_hours: settle(),
            session_delete_hours: delete(),
            upload_delete_hours: upload_delete(),
            max_terminals: max_terminals(),
            auto_update: true,
            resource_guard: Default::default(),
        }
    }
}
impl Settings {
    pub fn validate(&self) -> Result<()> {
        validation::ensure(self.version == 1, "Unsupported settings version.")?;
        validation::color(&self.accent_color)?;
        validation::color(&self.background_color)?;
        if let Some(path) = &self.shell_executable {
            crate::settings_validation::path(path, 32767)?;
        }
        if let Some(Some(profile)) = &self.terminal_profile_id {
            crate::settings_validation::profile(profile)?;
        }
        validation::ensure(
            (1..=100).contains(&self.history_page_size),
            "Invalid history page size.",
        )?;
        for hours in [self.session_settle_hours, self.session_delete_hours] {
            validation::ensure(
                hours.is_finite() && (1.0..=87600.0).contains(&hours),
                "Invalid session retention hours.",
            )?;
        }
        validation::ensure(
            self.upload_delete_hours <= UPLOAD_DELETE_HOURS_MAX,
            "Invalid terminal upload retention hours.",
        )?;
        validation::ensure(
            (1..=MAX_TERMINALS_LIMIT).contains(&self.max_terminals),
            "Invalid maximum number of terminals.",
        )?;
        validation::ensure(self.process_rules.len() <= 100, "Too many process rules.")?;
        let mut ids = std::collections::HashSet::new();
        for rule in &self.process_rules {
            rule.validate()?;
            validation::ensure(ids.insert(&rule.id), "Duplicate process rule ID.")?;
        }
        if self.resource_guard.config.is_some() {
            self.resource_guard.parsed().map_err(|error| {
                crate::Error::new(
                    crate::ErrorCode::Validation,
                    &format!("Resource guard config: {error}"),
                )
            })?;
        }
        crate::validate_env(&self.terminal_env, false)
    }
    /// These settings as every 0.10 build reads them. The beta builds parse settings
    /// strictly, so the store and the remote wire carry only these fields, and
    /// the ones removed here travel on their own.
    pub fn beta_compatible_json(&self) -> Result<serde_json::Value> {
        let mut value = serde_json::to_value(self).map_err(|_| {
            crate::Error::new(crate::ErrorCode::Internal, "Settings encoding failed.")
        })?;
        if let Some(fields) = value.as_object_mut() {
            fields.remove("uploadDeleteHours");
            fields.remove("maxTerminals");
            fields.remove("resourceGuard");
        }
        Ok(value)
    }
    /// How long finished terminal uploads are kept. `None` keeps them.
    pub fn upload_retention(&self) -> Option<std::time::Duration> {
        (self.upload_delete_hours > 0)
            .then(|| std::time::Duration::from_secs(u64::from(self.upload_delete_hours) * 3600))
    }
    /// Explicit profiles are opaque metadata, including unavailable WSL entries.
    /// Only an absent/null profile falls back to the configured shell intent.
    pub fn project_preferences(&self, local: &Preferences) -> Result<Preferences> {
        let profile = ProfileId::new(
            self.terminal_profile_id
                .as_ref()
                .and_then(Option::as_deref)
                .unwrap_or(self.shell_id.profile_name()),
        )?;
        Ok(Preferences {
            accent_color: self.accent_color.clone(),
            background_color: self.background_color.clone(),
            default_profile_id: profile,
            ..local.clone()
        })
    }
    pub fn patched(&self, patch: SettingsPatch) -> Result<Self> {
        let mut next = self.clone();
        macro_rules! apply { ($($field:ident),* $(,)?) => { $(if let Some(value) = patch.$field { next.$field = value; })* }; }
        apply!(
            version,
            accent_color,
            background_color,
            adapter_id,
            shell_id,
            shell_executable,
            process_rules,
            history_page_size,
            session_settle_hours,
            session_delete_hours,
            upload_delete_hours,
            max_terminals,
            auto_update,
            resource_guard
        );
        if let Some(env) = patch.terminal_env {
            next.terminal_env = crate::normalize_env(env, false)?;
        }
        if let Some(profile) = patch.terminal_profile_id {
            next.terminal_profile_id = Some(profile);
        }
        next.validate()?;
        Ok(next)
    }
}
