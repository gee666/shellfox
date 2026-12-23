//! Host settings that the 0.10.0-beta builds don't know. Those builds parse the
//! `global_settings` row strictly and refuse an unknown field, and an update that fails its
//! first start rolls back to them. So these settings live in a table of their own, which
//! older builds never read, and the store version stays the same.
use crate::storage::storage_error;
use rusqlite::{Connection, OptionalExtension};
use shellfox_core::{Result, Settings};

const UPLOAD_DELETE_HOURS: &str = "uploadDeleteHours";
const MAX_TERMINALS: &str = "maxTerminals";
const RESOURCE_GUARD: &str = "resourceGuard";

/// Runs at every open, so a store an older build created gains the table too.
pub(crate) fn create(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS host_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
    )
    .map_err(storage_error)
}
pub(crate) fn write(db: &Connection, settings: &Settings) -> Result<()> {
    let guard = serde_json::to_string(&settings.resource_guard).map_err(storage_error)?;
    for (key, value) in [
        (
            UPLOAD_DELETE_HOURS,
            settings.upload_delete_hours.to_string(),
        ),
        (MAX_TERMINALS, settings.max_terminals.to_string()),
        (RESOURCE_GUARD, guard),
    ] {
        db.execute(
            "INSERT INTO host_settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            (key, value),
        )
        .map_err(storage_error)?;
    }
    Ok(())
}
/// Missing rows keep the defaults `settings` already has.
pub(crate) fn read(db: &Connection, settings: &mut Settings) -> Result<()> {
    let value = |key: &str| -> Result<Option<String>> {
        db.query_row(
            "SELECT value FROM host_settings WHERE key=?1",
            [key],
            |row| row.get(0),
        )
        .optional()
        .map_err(storage_error)
    };
    if let Some(hours) = value(UPLOAD_DELETE_HOURS)? {
        settings.upload_delete_hours = hours.parse().map_err(storage_error)?;
    }
    if let Some(count) = value(MAX_TERMINALS)? {
        settings.max_terminals = count.parse().map_err(storage_error)?;
    }
    if let Some(guard) = value(RESOURCE_GUARD)? {
        let mut guard: shellfox_core::ResourceGuardSettings =
            serde_json::from_str(&guard).map_err(storage_error)?;
        // A config a later build saved may not parse here. The store must still open,
        // so the guard falls back to the shipped config.
        if let Some(Err(error)) = guard.config.is_some().then(|| guard.parsed()) {
            eprintln!("Shellfox host: the saved resource guard config is invalid ({error}); using the default.");
            guard.config = None;
        }
        settings.resource_guard = guard;
    }
    Ok(())
}
