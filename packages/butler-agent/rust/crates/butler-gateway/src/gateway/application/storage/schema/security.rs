use super::super::AppStorageError;
use rusqlite::Connection;

pub(super) fn create(db: &Connection) -> Result<(), AppStorageError> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS paired_devices (
        id TEXT PRIMARY KEY, secret_hash BLOB NOT NULL, name TEXT NOT NULL,
        ip TEXT NOT NULL, created_at INTEGER NOT NULL, last_seen_at INTEGER NOT NULL,
        revoked_at INTEGER
    );
    CREATE TABLE IF NOT EXISTS pairing_invites (
        id TEXT PRIMARY KEY, code_hash BLOB NOT NULL UNIQUE,
        uses_left INTEGER NOT NULL, expires_at INTEGER NOT NULL,
        created_at INTEGER NOT NULL, revoked_at INTEGER
    );",
    )
    .map_err(AppStorageError::sqlite)?;
    super::migration::ensure_column(
        db,
        "paired_devices",
        "kind",
        "TEXT NOT NULL DEFAULT 'browser'",
    )?;
    super::migration::ensure_column(db, "paired_devices", "noise_static", "BLOB")?;
    super::migration::ensure_column(db, "paired_devices", "push_token", "TEXT")?;
    super::migration::ensure_column(db, "paired_devices", "push_lang", "TEXT")?;
    super::migration::ensure_column(db, "paired_devices", "push_kinds", "TEXT")?;
    super::migration::ensure_column(
        db,
        "paired_devices",
        "origin",
        "TEXT NOT NULL DEFAULT 'remote'",
    )?;
    // One-time rewrite of values the product itself wrote: a browser's name was
    // generated English text, never user input. Its origin moves to the origin
    // column and the name is cleared so the App labels it in the UI language.
    // Rewritten rows no longer match, so later starts change nothing.
    db.execute_batch(
        "UPDATE paired_devices SET origin='local' WHERE kind='browser' AND name='This computer · browser';
         UPDATE paired_devices SET name='' WHERE kind='browser'
           AND name IN ('This computer · browser','Remote device · browser');",
    )
    .map_err(AppStorageError::sqlite)
}
