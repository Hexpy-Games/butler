//! Durable transcript byte boundary identity.

use crate::gateway::application::storage::CachedSql;
use rusqlite::{Connection, OptionalExtension, params};

use super::super::storage::{AppStorageCode, AppStorageError};
use crate::gateway::app_session_hint;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Checkpoint {
    pub chat_id: String,
    pub session_id: String,
    pub path: String,
    pub device: u64,
    pub inode: u64,
    pub projected_bytes: u64,
    // Bun persists fs.stat.mtimeMs, which can be a fractional SQLite REAL.
    pub modified_at_ms: f64,
    pub trailing: Vec<u8>,
    pub boundary_anchor: Vec<u8>,
    pub spool_path: String,
    pub spool_bytes: u64,
    pub spool_end_offset: u64,
}

/// `trailing` holds at most one partial record. Checkpoints written by the
/// native cutover kept the whole unread rest of the transcript here (tens of
/// MB). Loading drops a longer value and the file is read again from
/// `projected_bytes`: the next read starts at `projected_bytes +
/// trailing.len()`, where the file still holds those bytes.
const MAX_TRAILING_BYTES: usize = 128 * 1024;

pub(super) fn load(db: &Connection, chat_id: &str) -> Result<Option<Checkpoint>, AppStorageError> {
    let oversized = db
        .query_row_cached(
            "SELECT length(trailing_text)>?2 FROM app_transcript_projection_checkpoints \
             WHERE chat_id=?1",
            params![chat_id, MAX_TRAILING_BYTES.div_ceil(3) * 4],
            |row| row.get::<_, bool>(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    if oversized == Some(true) {
        db.execute_cached(
            "UPDATE app_transcript_projection_checkpoints SET trailing_text='' WHERE chat_id=?1",
            [chat_id],
        )
        .map_err(AppStorageError::sqlite)?;
    }
    db.query_row_cached(
        "SELECT chat_id,session_id,transcript_path,file_device,file_inode,projected_bytes,\
         modified_at_ms,trailing_text,boundary_anchor_text,spool_path,spool_bytes,spool_end_offset \
         FROM app_transcript_projection_checkpoints WHERE chat_id=?1",
        [chat_id],
        |row| {
            Ok(Checkpoint {
                chat_id: row.get(0)?,
                session_id: row.get(1)?,
                path: row.get(2)?,
                device: row.get(3)?,
                inode: row.get(4)?,
                projected_bytes: row.get(5)?,
                modified_at_ms: row.get(6)?,
                trailing: decode(&row.get::<_, String>(7)?),
                boundary_anchor: decode(&row.get::<_, String>(8)?),
                spool_path: row.get(9)?,
                spool_bytes: row.get(10)?,
                spool_end_offset: row.get(11)?,
            })
        },
    )
    .optional()
    .map_err(AppStorageError::sqlite)
}

/// Whether `chat` owns the runtime session a record comes from.
pub(super) fn owns(db: &Connection, chat: &str, session: &str) -> Result<bool, AppStorageError> {
    let hint = db
        .query_row_cached(
            "SELECT runtime_session_hint FROM chats WHERE id=?1",
            [chat],
            |row| row.get::<_, Option<String>>(0),
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    Ok(hint.is_some_and(|hint| hint.unwrap_or_else(|| app_session_hint(chat)) == session))
}

pub(super) fn save(db: &Connection, value: &Checkpoint, now: &str) -> Result<(), AppStorageError> {
    // A delta-only flush commits its final cursor with every receipt in the
    // same transaction. Encoding intermediate unread tails does no useful work.
    if super::non_final::batch::active() {
        return Ok(());
    }
    // A clear can move the session while its records are being projected; the
    // next sync reads them with the current owner.
    if !owns(db, &value.chat_id, &value.session_id)? {
        return Err(AppStorageError::new(
            AppStorageCode::AppStagedOutboundIdentityConflict,
            "Transport staged outbound identity conflict",
        ));
    }
    db.execute_cached(
        "INSERT INTO app_transcript_projection_checkpoints(chat_id,session_id,transcript_path,\
         file_device,file_inode,projected_bytes,modified_at_ms,trailing_text,boundary_anchor_text,\
         spool_path,spool_bytes,spool_end_offset,updated_at) VALUES(?1,?2,?3,?4,?5,?6,?7,\
         ?8,?9,?10,?11,?12,?13) ON CONFLICT(chat_id) DO UPDATE SET session_id=excluded.session_id,\
         transcript_path=excluded.transcript_path,file_device=excluded.file_device,file_inode=excluded.file_inode,\
         projected_bytes=excluded.projected_bytes,modified_at_ms=excluded.modified_at_ms,\
         trailing_text=excluded.trailing_text,boundary_anchor_text=excluded.boundary_anchor_text,\
         spool_path=excluded.spool_path,spool_bytes=excluded.spool_bytes,\
         spool_end_offset=excluded.spool_end_offset,updated_at=excluded.updated_at",
        params![value.chat_id,value.session_id,value.path,value.device,value.inode,
            value.projected_bytes,value.modified_at_ms,encode(&value.trailing),
            encode(&value.boundary_anchor),value.spool_path,value.spool_bytes,
            value.spool_end_offset,now],
    )
    .map_err(AppStorageError::sqlite)?;
    Ok(())
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
fn encode(bytes: &[u8]) -> String {
    let mut result = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let value = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        result.push(ALPHABET[((value >> 18) & 63) as usize] as char);
        result.push(ALPHABET[((value >> 12) & 63) as usize] as char);
        result.push(if chunk.len() > 1 {
            ALPHABET[((value >> 6) & 63) as usize] as char
        } else {
            '='
        });
        result.push(if chunk.len() > 2 {
            ALPHABET[(value & 63) as usize] as char
        } else {
            '='
        });
    }
    result
}
fn decode(value: &str) -> Vec<u8> {
    let mut output = Vec::with_capacity(value.len() / 4 * 3);
    for chunk in value.as_bytes().as_chunks::<4>().0 {
        let Some(a) = index(chunk[0]) else {
            return Vec::new();
        };
        let Some(b) = index(chunk[1]) else {
            return Vec::new();
        };
        let c = if chunk[2] == b'=' {
            0
        } else if let Some(v) = index(chunk[2]) {
            v
        } else {
            return Vec::new();
        };
        let d = if chunk[3] == b'=' {
            0
        } else if let Some(v) = index(chunk[3]) {
            v
        } else {
            return Vec::new();
        };
        let bits = (u32::from(a) << 18) | (u32::from(b) << 12) | (u32::from(c) << 6) | u32::from(d);
        let [_, first, second, third] = bits.to_be_bytes();
        output.push(first);
        if chunk[2] != b'=' {
            output.push(second);
        }
        if chunk[3] != b'=' {
            output.push(third);
        }
    }
    output
}
fn index(byte: u8) -> Option<u8> {
    ALPHABET
        .iter()
        .position(|candidate| *candidate == byte)
        .map(|value| u8::try_from(value).unwrap_or(u8::MAX))
}
