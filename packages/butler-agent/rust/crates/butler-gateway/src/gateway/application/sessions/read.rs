use crate::gateway::AppListPage;
use rusqlite::{Connection, OptionalExtension, Row, params_from_iter};
use serde_json::Value;

use super::reads::{read_marker_columns, unread};
use super::{AppStorageError, contracts::*, json_error};
use crate::gateway::application::message_visibility::owner_visible;
use crate::gateway::application::storage::AppStorageCode;
use crate::gateway::application::storage::CachedSql;
use butler_core::public_text::trim_js_whitespace;

pub(super) struct WorkspaceProject {
    pub id: String,
    pub display_name: String,
    pub workspace_path: String,
    pub ledger_project_id: Option<String>,
}

pub(super) fn workspace_project(
    db: &Connection,
    project_id: &str,
) -> Result<WorkspaceProject, AppStorageError> {
    db.query_row(
        "SELECT id,display_name,workspace_path,ledger_project_id FROM projects WHERE id=?1",
        [project_id],
        |row| {
            Ok(WorkspaceProject {
                id: row.get(0)?,
                display_name: row.get(1)?,
                workspace_path: row.get(2)?,
                ledger_project_id: row.get(3)?,
            })
        },
    )
    .optional()
    .map_err(AppStorageError::sqlite)?
    .ok_or_else(|| {
        AppStorageError::new(
            AppStorageCode::SessionWorktreeCreationFailed,
            "Project session worktree could not be created.",
        )
    })
}

const SESSION_SELECT: &str = concat!(
    r"
SELECT c.id,c.kind,c.title,c.project_id,c.created_at,c.updated_at,
 (SELECT m.text FROM app_message_owners o CROSS JOIN messages m
   WHERE o.chat_id=c.id AND m.chat_id=o.source_chat_id
   AND m.rowid BETWEEN o.first_rowid AND o.last_rowid
   AND NOT(m.role='assistant' AND m.safe_error_code IS NOT NULL
     AND m.safe_error_code IN ('app_turn_queue_failed','goal_completion_incomplete'))
   AND ",
    owner_visible!(),
    r"
   ORDER BY m.rowid DESC LIMIT 1) AS last_message_preview,
 t.state AS active_turn_state,
 t.safe_status_label,
 t.safe_status_label_parameters_json,
 t.safe_status_content_json,
 t.safe_error_code AS active_turn_safe_error_code,
 t.id AS latest_turn_id,
 c.pinned,c.archived,
 (SELECT COUNT(*) FROM app_automations a WHERE a.target_session_id=c.id AND a.state!='deleted'),
 (SELECT display_name FROM projects p WHERE p.id=c.project_id) AS project_display_name,
 c.runtime_session_hint,
 ",
    read_marker_columns!(),
    r"
 ,c.computer_id,t.safe_status_label_key
FROM chats c
LEFT JOIN turns t ON t.rowid=(
 SELECT latest.rowid FROM turns latest WHERE latest.chat_id=c.id ORDER BY latest.rowid DESC LIMIT 1
)
"
);

struct SessionRow {
    runtime_session_hint: Option<String>,
    id: String,
    kind: String,
    title: String,
    project_id: Option<String>,
    created_at: String,
    updated_at: String,
    preview: Option<String>,
    state: Option<String>,
    label: Option<String>,
    label_key: Option<String>,
    parameters: Option<String>,
    content: Option<String>,
    safe_error: Option<String>,
    latest_turn_id: Option<String>,
    pinned: i64,
    archived: i64,
    automation_target_count: i64,
    project_display_name: Option<String>,
    latest_reply_rowid: Option<i64>,
    read_rowid: i64,
    computer_id: Option<String>,
}

fn session_row(row: &Row<'_>) -> rusqlite::Result<SessionRow> {
    Ok(SessionRow {
        runtime_session_hint: row.get(17)?,
        id: row.get(0)?,
        kind: row.get(1)?,
        title: row.get(2)?,
        project_id: row.get(3)?,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        preview: row.get(6)?,
        state: row.get(7)?,
        label: row.get(8)?,
        label_key: row.get(21)?,
        parameters: row.get(9)?,
        content: row.get(10)?,
        safe_error: row.get(11)?,
        latest_turn_id: row.get(12)?,
        pinned: row.get(13)?,
        archived: row.get(14)?,
        automation_target_count: row.get(15)?,
        project_display_name: row.get(16)?,
        latest_reply_rowid: row.get(18)?,
        read_rowid: row.get(19)?,
        computer_id: row.get(20)?,
    })
}

pub(in crate::gateway::application) fn session(
    db: &Connection,
    id: &str,
) -> Result<AppSessionSummary, AppStorageError> {
    let sql = format!("{SESSION_SELECT} WHERE c.id=?1");
    let row = db
        .query_row_cached(&sql, [id], session_row)
        .optional()
        .map_err(AppStorageError::sqlite)?
        .ok_or_else(|| {
            AppStorageError::new(AppStorageCode::SessionNotFound, "Session not found.")
        })?;
    let mut summary = project(row)?;
    let seed: Option<String> = db.query_row_cached(
        "SELECT seed_json FROM app_session_branches WHERE target_session_id=?1 AND state='ready'",
        [id], |row| row.get(0),
    ).optional().map_err(AppStorageError::sqlite)?;
    summary.branch_seed = seed
        .map(|raw| serde_json::from_str(&raw).map_err(json_error))
        .transpose()?;
    summary.imported = db
        .query_row_cached(
            "SELECT i.agent,i.turns,i.summary,m.id
             FROM app_agent_session_imports i
             LEFT JOIN messages m ON m.rowid=i.through_rowid AND m.chat_id=i.chat_id
             WHERE i.chat_id=?1 AND i.state='ready'",
            [id],
            |row| {
                let agent: String = row.get(0)?;
                let program = butler_platform::agent_homes::Agent::ALL
                    .into_iter()
                    .find(|source| source.key() == agent)
                    .map_or(agent.as_str(), |source| source.name());
                Ok(AppImportedConversation {
                    program: program.to_owned(),
                    turns: row.get(1)?,
                    summary: row.get(2)?,
                    through_message_id: row.get(3)?,
                })
            },
        )
        .optional()
        .map_err(AppStorageError::sqlite)?;
    Ok(summary)
}

pub(super) fn chats(
    db: &Connection,
    page: Option<&AppListPage>,
) -> Result<Vec<AppChatSummary>, AppStorageError> {
    let mut params = Vec::new();
    let tail = list_after(page, false, &mut params);
    let tie = if page.is_some() {
        ",c.id DESC"
    } else {
        ",c.rowid ASC"
    };
    let sql = format!(
        "SELECT c.id,c.title,c.kind,c.project_id,c.created_at,c.updated_at FROM chats c \
         WHERE {tail} AND NOT EXISTS(SELECT 1 FROM app_pending_chats p \
         WHERE p.chat_id=c.id) \
         ORDER BY c.updated_at DESC,c.created_at DESC{tie} LIMIT ?"
    );
    params.push(page.map_or(-1, |page| i64::from(page.limit)).into());
    let mut statement = db.prepare_cached(&sql).map_err(AppStorageError::sqlite)?;
    let rows = statement
        .query_map(params_from_iter(params), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .map_err(AppStorageError::sqlite)?;
    rows.map(|row| {
        let (id, title, kind, project_id, created_at, updated_at) =
            row.map_err(AppStorageError::sqlite)?;
        Ok(AppChatSummary {
            epic_ids: Vec::new(),
            id,
            title,
            kind: chat_kind(&kind)?,
            project_id,
            created_at,
            updated_at,
        })
    })
    .collect()
}

pub(super) fn sessions(
    db: &Connection,
    kind: Option<&str>,
    project_id: Option<&str>,
) -> Result<Vec<AppSessionSummary>, AppStorageError> {
    sessions_page(db, kind, project_id, None)
}

pub(super) fn sessions_page(
    db: &Connection,
    kind: Option<&str>,
    project_id: Option<&str>,
    page: Option<AppListPage>,
) -> Result<Vec<AppSessionSummary>, AppStorageError> {
    let mut params = Vec::new();
    let tail = list_after(page.as_ref(), true, &mut params);
    let mut sql = format!(
        "{SESSION_SELECT} WHERE {tail} AND NOT EXISTS(\
      SELECT 1 FROM app_pending_chats p WHERE p.chat_id=c.id)"
    );
    if let Some(kind) = kind.filter(|value| !value.is_empty()) {
        sql.push_str(" AND c.kind=?");
        params.push(kind.to_owned().into());
    }
    if let Some(project_id) = project_id.filter(|value| !value.is_empty()) {
        sql.push_str(" AND c.project_id=?");
        params.push(project_id.to_owned().into());
    }
    sql.push_str(" ORDER BY c.pinned DESC,c.updated_at DESC,c.created_at DESC");
    sql.push_str(if page.is_some() {
        ",c.id DESC"
    } else {
        ",c.rowid ASC"
    });
    if let Some(page) = page {
        sql.push_str(" LIMIT ?");
        params.push(i64::from(page.limit).into());
    }
    let mut statement = db.prepare_cached(&sql).map_err(AppStorageError::sqlite)?;
    statement
        .query_map(params_from_iter(params), session_row)
        .map_err(AppStorageError::sqlite)?
        .map(|row| project(row.map_err(AppStorageError::sqlite)?))
        .collect()
}

pub(super) fn archives(
    db: &Connection,
) -> Result<Vec<(String, AppSessionSummary)>, AppStorageError> {
    let sql = format!(
        "{SESSION_SELECT} WHERE c.archived=1 AND NOT EXISTS(\
         SELECT 1 FROM app_pending_chats p WHERE p.chat_id=c.id)\
         ORDER BY c.updated_at DESC,c.created_at DESC"
    );
    let mut statement = db.prepare_cached(&sql).map_err(AppStorageError::sqlite)?;
    statement
        .query_map([], session_row)
        .map_err(AppStorageError::sqlite)?
        .map(|row| {
            let row = row.map_err(AppStorageError::sqlite)?;
            let key = format!("{}:{}", row.updated_at, row.created_at);
            Ok((key, project(row)?))
        })
        .collect()
}

fn project(row: SessionRow) -> Result<AppSessionSummary, AppStorageError> {
    let hide_label = matches!(
        row.state.as_deref(),
        Some("retrying" | "waiting_for_tool" | "delivered" | "cancelled")
    );
    let label = row
        .label
        .as_deref()
        .map(trim_js_whitespace)
        .filter(|text| !text.is_empty())
        .filter(|_| !hide_label)
        .filter(|_| {
            !matches!(
                row.safe_error.as_deref(),
                Some(
                    "internal_recovery_required"
                        | "goal_completion_incomplete"
                        | "app_turn_queue_failed"
                        | "completion_review_incomplete"
                )
            )
        });
    let state_key = state_label_key(row.state.as_deref());
    let label_key = label.and_then(|_| state_key.map(str::to_owned).or(row.label_key));
    let stored_label = label.filter(|_| state_key.is_none());
    let parameters = stored_label
        .and(row.parameters.as_deref())
        .filter(|encoded| !encoded.is_empty())
        .map(serde_json::from_str::<Value>)
        .transpose()
        .map_err(json_error)?;
    let content = stored_label
        .and(row.content.as_deref())
        .filter(|encoded| !encoded.is_empty())
        .map(serde_json::from_str::<Value>)
        .transpose()
        .map_err(json_error)?;
    let preview = preview(row.preview.as_deref());
    let project_id = row.project_id.clone();
    let project = project_id
        .clone()
        .zip(row.project_display_name)
        .map(|(id, display_name)| super::contracts::AppSessionProject { id, display_name });
    Ok(AppSessionSummary {
        epic_ids: Vec::new(),
        latest_turn_id: row.latest_turn_id,
        skills_used: Vec::new(),
        work_progress: None,
        branch_seed: None,
        imported: None,
        id: row.id.clone(),
        kind: chat_kind(&row.kind)?,
        title: row.title,
        project_id,
        project,
        session_hint: row
            .runtime_session_hint
            .unwrap_or_else(|| crate::gateway::app_session_hint(&row.id)),
        created_at: row.created_at,
        updated_at: row.updated_at.clone(),
        last_activity_at: row.updated_at,
        last_message_preview: preview,
        active_turn_state: row.state,
        running_delegated_work: false,
        attention_required: false,
        attention_source: None,
        subtasks: Vec::new(),
        safe_status_label: label.map(str::to_owned),
        safe_status_label_key: label_key,
        safe_status_label_parameters: parameters,
        safe_status_content: content,
        unread: unread(row.latest_reply_rowid, row.read_rowid),
        pinned: row.pinned == 1,
        archived: row.archived == 1,
        automation_target_count: u64::try_from(row.automation_target_count.max(0))
            .unwrap_or_default(),
        branch: None,
        computer_id: row.computer_id,
        computer_name: None,
    })
}

fn state_label_key(state: Option<&str>) -> Option<&'static str> {
    match state? {
        "accepted" => Some("accepted"),
        "waiting_for_form" => Some("waiting_for_form"),
        "cancelling" => Some("stopping"),
        "failed" | "runtime_fault" => Some("failed"),
        _ => None,
    }
}

fn chat_kind(value: &str) -> Result<AppChatKind, AppStorageError> {
    match value {
        "chat" => Ok(AppChatKind::Chat),
        "project" => Ok(AppChatKind::Project),
        _ => Err(AppStorageError::new(
            AppStorageCode::AppSessionKindInvalid,
            "Invalid stored session kind",
        )),
    }
}

fn preview(preview: Option<&str>) -> Option<String> {
    preview
        .map(trim_js_whitespace)
        .filter(|text| !text.is_empty())
        .map(|text| {
            if text.encode_utf16().count() > 96 {
                format!(
                    "{}...",
                    butler_core::json::Utf16Slice::new(text, 0, 93).utf8_lossy()
                )
            } else {
                text.to_owned()
            }
        })
}

// Seek against live rows using the last returned tuple, even if that row changes.
fn list_after(
    page: Option<&AppListPage>,
    pinned: bool,
    params: &mut Vec<rusqlite::types::Value>,
) -> String {
    let mut tail = "c.archived=0".to_owned();
    if let Some(cursor) = page.map(|page| &page.cursor)
        && let Some(after) = &cursor.after
    {
        if pinned {
            tail.push_str(" AND (c.pinned,c.updated_at,c.created_at,c.id) < (?,?,?,?)");
            params.push(i64::from(cursor.pinned).into());
        } else {
            tail.push_str(" AND (c.updated_at,c.created_at,c.id) < (?,?,?)");
        }
        params.extend([
            cursor.updated_at.clone().into(),
            cursor.created_at.clone().into(),
            after.clone().into(),
        ]);
    }
    tail
}
