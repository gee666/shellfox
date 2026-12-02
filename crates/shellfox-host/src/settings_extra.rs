//! Host settings that the 0.10.0-beta builds don't know. Those builds parse the
//! `global_settings` row strictly and refuse an unknown field, and an update that fails its
//! first start rolls back to them. So these settings live in a table of their own, which
//! older builds never read, and the store version stays the same.
use crate::storage::storage_error;
use rusqlite::{Connection, OptionalExtension};
use shellfox_core::{Result, Settings};

const UPLOAD_DELETE_HOURS: &str = "uploadDeleteHours";

/// Runs at every open, so a store an older build created gains the table too.
pub(crate) fn create(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS host_settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
    )
    .map_err(storage_error)
}
pub(crate) fn write(db: &Connection, settings: &Settings) -> Result<()> {
    db.execute(
        "INSERT INTO host_settings VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        (UPLOAD_DELETE_HOURS, settings.upload_delete_hours.to_string()),
    )
    .map_err(storage_error)?;
    Ok(())
}
/// Missing rows keep the defaults `settings` already has.
pub(crate) fn read(db: &Connection, settings: &mut Settings) -> Result<()> {
    let hours: Option<String> = db
        .query_row(
            "SELECT value FROM host_settings WHERE key=?1",
            [UPLOAD_DELETE_HOURS],
            |row| row.get(0),
        )
        .optional()
        .map_err(storage_error)?;
    if let Some(hours) = hours {
        settings.upload_delete_hours = hours.parse().map_err(storage_error)?;
    }
    Ok(())
}
