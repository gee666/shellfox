use crate::{
    session_facts,
    storage::{encode, storage_error, tab_row, Data},
    Result,
};
use rusqlite::Connection;

/// Activity changes only session metadata and host state. Do not rebuild tabs,
/// requests or creation facts (including their journal entries) for a TTL touch.
pub(crate) fn save_activity(db: &Connection, data: &Data) -> Result<()> {
    data.validate()?;
    let mut update = db
        .prepare_cached("UPDATE sessions SET value=?2 WHERE id=?1 AND value<>?2")
        .map_err(storage_error)?;
    for session in &data.sessions {
        let mut metadata = session.clone();
        metadata.tabs.clear();
        update
            .execute(rusqlite::params![
                session.id.to_string(),
                encode(&metadata)?
            ])
            .map_err(storage_error)?;
    }
    db.execute(
        "UPDATE host_state SET value=? WHERE id=1",
        [encode(&data.state)?],
    )
    .map_err(storage_error)?;
    Ok(())
}

pub(crate) fn save(db: &Connection, data: &Data) -> Result<()> {
    data.validate()?;
    db.execute_batch("DELETE FROM session_creation_facts; DELETE FROM requests; DELETE FROM tabs; DELETE FROM sessions;")
        .map_err(storage_error)?;
    for session in &data.sessions {
        let mut metadata = session.clone();
        metadata.tabs.clear();
        db.execute(
            "INSERT INTO sessions VALUES(?,?)",
            rusqlite::params![session.id.to_string(), encode(&metadata)?],
        )
        .map_err(storage_error)?;
        for tab in &session.tabs {
            db.execute(
                "INSERT INTO tabs VALUES(?,?,?,?)",
                rusqlite::params![
                    tab.id.to_string(),
                    session.id.to_string(),
                    tab.ordinal,
                    encode(&tab_row(tab)?)?
                ],
            )
            .map_err(storage_error)?;
        }
    }
    for (request, session) in &data.requests {
        db.execute(
            "INSERT INTO requests VALUES(?,?)",
            rusqlite::params![request.to_string(), session.to_string()],
        )
        .map_err(storage_error)?;
    }
    session_facts::save(db, &data.creation_facts)?;
    db.execute(
        "UPDATE host_state SET value=? WHERE id=1",
        [encode(&data.state)?],
    )
    .map_err(storage_error)?;
    Ok(())
}
