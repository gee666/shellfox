//! A partial settings update.
use crate::{EnvVar, SettingsAdapter, SettingsShell};
use serde::{Deserialize, Serialize};

/// Missing fields preserve the latest committed value. Null is legal only for
/// shellExecutable and terminalProfileId, where it clears the value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SettingsPatch {
    #[serde(
        default,
        deserialize_with = "crate::settings_validation::version_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub version: Option<u8>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub accent_color: Option<String>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub background_color: Option<String>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub adapter_id: Option<SettingsAdapter>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub shell_id: Option<SettingsShell>,
    #[serde(
        default,
        deserialize_with = "crate::settings::present_nullable",
        skip_serializing_if = "Option::is_none"
    )]
    pub shell_executable: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "crate::settings::present_nullable",
        skip_serializing_if = "Option::is_none"
    )]
    pub terminal_profile_id: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub process_rules: Option<Vec<crate::SettingsProcessRule>>,
    #[serde(
        default,
        deserialize_with = "crate::settings_validation::count_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub history_page_size: Option<u32>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub session_settle_hours: Option<f64>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub session_delete_hours: Option<f64>,
    #[serde(
        default,
        deserialize_with = "crate::settings_validation::count_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub upload_delete_hours: Option<u32>,
    #[serde(
        default,
        deserialize_with = "crate::settings_validation::count_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_terminals: Option<u32>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub auto_update: Option<bool>,
    #[serde(
        default,
        deserialize_with = "crate::settings_validation::environment_patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub terminal_env: Option<Vec<EnvVar>>,
    #[serde(
        default,
        deserialize_with = "not_null",
        skip_serializing_if = "Option::is_none"
    )]
    pub resource_guard: Option<crate::ResourceGuardSettings>,
}
fn not_null<'de, D, T>(de: D) -> std::result::Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(de).map(Some)
}
