use butler_runtime::capabilities::report_block::{ReportItem, ReportProgress, ReportRef};
use chrono::{DateTime, SecondsFormat, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use super::{AppApplication, AppStorageError, GatewayApplicationError, compose, wording};
use crate::gateway::application::{
    AppCanonOperation,
    message_visibility::{imported_message, owner_visible},
};

const LIMIT: usize = 50;
const SQL: fn(rusqlite::Error) -> AppStorageError = AppStorageError::sqlite;

pub(super) struct Item {
    pub report: ReportItem,
    pub facts: Value,
}

pub(super) struct Section {
    pub key: &'static str,
    pub omitted: u64,
    pub items: Vec<Item>,
}

impl Item {
    pub(super) fn new(
        kind: &str,
        id: String,
        title: String,
        at: impl Into<Option<String>>,
        facts: Value,
    ) -> Self {
        Self {
            report: ReportItem {
                id,
                kind: kind.into(),
                title,
                at: at.into(),
                text: None,
                tone: None,
                state: None,
                condition: None,
                progress: None,
                reference: None,
            },
            facts,
        }
    }
}

pub(super) fn reference() -> ReportRef {
    ReportRef {
        ask_id: None,
        ask_session_id: None,
        session_id: None,
        message_id: None,
        project_id: None,
        epic_id: None,
        automation_id: None,
    }
}

pub(super) async fn decisions(
    app: &AppApplication,
    covered: &str,
    language: &str,
) -> Result<(Section, bool), GatewayApplicationError> {
    let mut items = Vec::new();
    let mut omitted = 0;
    let mut new = false;
    let mut before = None;
    loop {
        let page = app.pending_asks_owned(None, LIMIT, before).await?;
        let asks: Vec<butler_turn::btcc::PendingAsk> = serde_json::from_value(page["asks"].clone())
            .map_err(GatewayApplicationError::internal_from)?;
        for ask in asks {
            new |= ask.created_at.as_str() > covered;
            if items.len() == LIMIT {
                omitted += 1;
                continue;
            }
            let kind = match ask.kind.as_str() {
                "approval" => "approval",
                "question" => "question",
                _ => "proposal",
            };
            let title = if kind == "proposal" {
                ask.title.clone()
            } else {
                ask.session_title
                    .clone()
                    .unwrap_or_else(|| wording::decision(language, kind).into())
            };
            let mut facts = json!({
                "summary": ask.summary,
                "chat_title": ask.session_title,
            });
            if kind != "approval" {
                facts["title"] = json!(ask.title);
            }
            let mut item = Item::new(kind, ask.ask_id.clone(), title, ask.waiting_since, facts);
            item.report.text = if kind == "question" {
                Some(ask.title)
            } else {
                ask.summary
            };
            item.report.reference = Some(ReportRef {
                ask_id: Some(ask.ask_id),
                ask_session_id: Some(ask.session_id),
                session_id: Some(ask.source_session_id),
                message_id: ask.source_message_id,
                ..reference()
            });
            items.push(item);
        }
        before = page["next_cursor"].as_str().map(str::to_owned);
        if before.is_none() {
            return Ok((
                Section {
                    key: "decide",
                    omitted,
                    items,
                },
                new,
            ));
        }
    }
}

pub(super) fn decision_texts(
    db: &Connection,
    section: &mut Section,
) -> Result<(), AppStorageError> {
    let mut query = db.prepare_cached(concat!(
        "SELECT substr(m.text,1,600) FROM messages m
         WHERE m.chat_id=?1 AND m.role=?2 AND length(trim(m.text))>0 AND ", owner_visible!(), " AND NOT ", imported_message!(),
        " AND NOT EXISTS(SELECT 1 FROM app_initiated_messages i WHERE i.message_id=m.id AND i.kind='briefing')
          AND (m.chat_id<>'general' OR m.rowid>COALESCE((SELECT MAX(last_rowid) FROM app_general_history),0))
         ORDER BY m.created_at DESC,m.id DESC LIMIT 1"
    )).map_err(SQL)?;
    for item in &mut section.items {
        if !matches!(item.report.kind.as_str(), "approval" | "question") {
            continue;
        }
        let Some(chat) = item
            .report
            .reference
            .as_ref()
            .and_then(|reference| reference.ask_session_id.as_deref())
        else {
            continue;
        };
        for (role, key) in [("user", "last_request"), ("assistant", "last_reply")] {
            if let Some(text) = query
                .query_row(params![chat, role], |row| row.get::<_, String>(0))
                .optional()
                .map_err(SQL)?
            {
                item.facts[key] = json!(text);
            }
        }
    }
    Ok(())
}

pub(super) async fn epics(
    app: &AppApplication,
    at: &str,
    language: &str,
) -> Result<Section, GatewayApplicationError> {
    let at = DateTime::parse_from_rfc3339(at)
        .map_err(GatewayApplicationError::internal_from)?
        .timestamp_millis();
    let answer = app
        .dependencies
        .canon
        .canon_operation(AppCanonOperation::ActivitySince { at, limit: LIMIT })
        .await?;
    let mut items = Vec::new();
    for row in answer["items"].as_array().into_iter().flatten() {
        let (Some(id), Some(at)) = (
            row["id"].as_str(),
            row["at"]
                .as_i64()
                .and_then(DateTime::<Utc>::from_timestamp_millis),
        ) else {
            continue;
        };
        let mut facts = row.as_object().cloned().unwrap_or_default();
        facts.remove("at");
        let mut item = Item::new(
            "epic",
            id.into(),
            string(row, "title"),
            at.to_rfc3339_opts(SecondsFormat::Millis, true),
            Value::Object(facts),
        );
        let total = row["total"].as_u64().unwrap_or_default();
        if total > 0 {
            item.report.progress = Some(ReportProgress {
                value: row["confirmed"].as_u64().unwrap_or_default(),
                max: total,
            });
        } else {
            let state = wording::epic_state(language, row["status"].as_str().unwrap_or_default());
            item.report.state = (!state.is_empty()).then(|| state.to_owned());
        }
        item.report.reference = Some(ReportRef {
            project_id: row["project_id"].as_str().map(str::to_owned),
            epic_id: Some(id.into()),
            ..reference()
        });
        items.push(item);
    }
    Ok(Section {
        key: "epics",
        omitted: answer["omitted"].as_u64().unwrap_or_default(),
        items,
    })
}

const CHAT_PERIOD_SQL: &str = concat!(
    "WITH period_messages AS (
       SELECT id,chat_id,role,text,created_at,turn_id,rowid FROM messages INDEXED BY messages_role_created_idx
       WHERE role='user' AND created_at>?1 AND created_at<=?2
       UNION ALL
       SELECT id,chat_id,role,text,updated_at,turn_id,rowid FROM messages INDEXED BY messages_role_updated_idx
       WHERE role='assistant' AND updated_at>?1 AND updated_at<=?2),
     visible AS MATERIALIZED (
       SELECT m.id,m.chat_id,m.role,m.text,m.created_at,m.turn_id FROM period_messages m WHERE ", owner_visible!(), " AND NOT ", imported_message!(),
    " AND NOT EXISTS(SELECT 1 FROM app_initiated_messages i WHERE i.message_id=m.id AND i.kind='briefing')
      AND (m.chat_id<>'general' OR m.rowid>COALESCE((SELECT MAX(last_rowid) FROM app_general_history),0))),
     active AS (
      SELECT v.chat_id,MAX(v.created_at) at FROM visible v LEFT JOIN turns t ON t.id=v.turn_id
      WHERE (v.role='assistant' AND length(trim(v.text))>0) OR (v.role='user' AND t.quiet=0) GROUP BY v.chat_id),
     ranked AS (
      SELECT *,ROW_NUMBER() OVER(PARTITION BY chat_id,role ORDER BY created_at,id) first,
       ROW_NUMBER() OVER(PARTITION BY chat_id,role ORDER BY created_at DESC,id DESC) last FROM visible),
     sources AS (
      SELECT r.chat_id,MAX(CASE WHEN role='user' AND first=1 THEN substr(text,1,600) END) first_request,
       MAX(CASE WHEN role='assistant' AND last=1 THEN substr(text,1,600) END) last_reply
       FROM ranked r GROUP BY r.chat_id),
     eligible AS (
      SELECT a.chat_id,a.at,c.title,c.project_id FROM active a CROSS JOIN chats c ON c.id=a.chat_id WHERE c.archived=0),
     included AS (
      SELECT *,COUNT(*) OVER() total FROM eligible WHERE chat_id NOT IN(SELECT value FROM json_each(?3))
      ORDER BY at DESC,chat_id LIMIT ?4)
     SELECT i.chat_id,i.title,i.at,p.display_name,s.first_request,s.last_reply,
      (SELECT t.state FROM visible v JOIN turns t ON t.id=v.turn_id WHERE v.chat_id=i.chat_id ORDER BY t.created_at DESC,t.rowid DESC LIMIT 1),
      i.total,(SELECT EXISTS(SELECT 1 FROM eligible))
     FROM included i JOIN sources s ON s.chat_id=i.chat_id LEFT JOIN projects p ON p.id=i.project_id
     UNION ALL SELECT NULL,NULL,NULL,NULL,NULL,NULL,NULL,0,EXISTS(SELECT 1 FROM eligible) WHERE NOT EXISTS(SELECT 1 FROM included)
     ORDER BY 3 DESC,1");

pub(super) fn chats(
    db: &Connection,
    from: &str,
    to: &str,
    exclude: &[&str],
    language: &str,
) -> Result<(Section, bool), AppStorageError> {
    let mut query = db.prepare_cached(CHAT_PERIOD_SQL).map_err(SQL)?;
    let mut rows = query
        .query(params![from, to, json!(exclude).to_string(), LIMIT])
        .map_err(SQL)?;
    let mut section = Section {
        key: "chats",
        omitted: 0,
        items: Vec::new(),
    };
    let mut new = false;
    while let Some(row) = rows.next().map_err(SQL)? {
        new = row.get(8).map_err(SQL)?;
        let Some(id) = row.get::<_, Option<String>>(0).map_err(SQL)? else {
            continue;
        };
        section.omitted = omitted(row, 7)?;
        let title: String = row.get(1).map_err(SQL)?;
        let mut item = Item::new(
            "session",
            id.clone(),
            title.clone(),
            row.get::<_, String>(2).map_err(SQL)?,
            json!({
                "title":title,"project": optional(row, 3)?, "first_request":optional(row, 4)?,
                "last_reply":optional(row, 5)?
            }),
        );
        let state = optional(row, 6)?;
        item.report.state = state
            .as_deref()
            .map(|state| wording::state(language, state).into());
        item.report.tone = match state.as_deref() {
            Some("delivered") => Some("success".into()),
            Some("failed" | "runtime_fault") => Some("danger".into()),
            _ => None,
        };
        item.report.reference = Some(ReportRef {
            session_id: Some(id),
            ..reference()
        });
        section.items.push(item);
    }
    Ok((section, new))
}

pub(super) fn schedules(
    db: &Connection,
    from: &str,
    to: &str,
    language: &str,
) -> Result<Section, AppStorageError> {
    let mut query = db.prepare_cached("SELECT id,title,last_run_at,last_safe_error_code,COUNT(*) OVER()
        FROM app_automations WHERE last_run_state='failed' AND state<>'deleted' AND last_run_at>?1 AND last_run_at<=?2
        ORDER BY last_run_at DESC,id LIMIT ?3").map_err(SQL)?;
    let mut rows = query.query(params![from, to, LIMIT]).map_err(SQL)?;
    let mut section = Section {
        key: "schedules",
        omitted: 0,
        items: Vec::new(),
    };
    while let Some(row) = rows.next().map_err(SQL)? {
        section.omitted = omitted(row, 4)?;
        let id: String = row.get(0).map_err(SQL)?;
        let title: String = row.get(1).map_err(SQL)?;
        let mut item = Item::new(
            "automation",
            id.clone(),
            title.clone(),
            row.get::<_, String>(2).map_err(SQL)?,
            json!({"title":title,"error_class":optional(row, 3)?}),
        );
        item.report.state = Some(wording::state(language, "failed").into());
        item.report.tone = Some("danger".into());
        item.report.reference = Some(ReportRef {
            automation_id: Some(id),
            ..reference()
        });
        section.items.push(item);
    }
    Ok(section)
}

pub(super) fn mail(db: &Connection, from: &str, to: &str) -> Result<Section, AppStorageError> {
    let mut query = db.prepare_cached("SELECT event_id,arrived_at,data_json,COUNT(*) OVER()
        FROM app_connector_events WHERE lane='later' AND briefed_at IS NULL AND arrived_at>=?1 AND arrived_at<=?2
        ORDER BY arrived_at DESC,event_id LIMIT ?3").map_err(SQL)?;
    let mut rows = query.query(params![from, to, LIMIT]).map_err(SQL)?;
    let mut section = Section {
        key: "mail",
        omitted: 0,
        items: Vec::new(),
    };
    while let Some(row) = rows.next().map_err(SQL)? {
        section.omitted = omitted(row, 3)?;
        let data: Value = serde_json::from_str(&row.get::<_, String>(2).map_err(SQL)?)
            .map_err(super::outbox::json_error)?;
        let display = compose::without_urls(data["from"]["display"].as_str().unwrap_or_default());
        let address = compose::without_urls(data["from"]["address"].as_str().unwrap_or_default());
        let sender = if display.trim().is_empty() {
            address.trim()
        } else {
            display.trim()
        };
        let subject = compose::without_urls(data["subject"].as_str().unwrap_or_default());
        let title = if subject.trim().is_empty() {
            sender
        } else {
            subject.trim()
        };
        if title.is_empty() {
            continue;
        }
        let snippet = compose::without_urls(data["snippet"].as_str().unwrap_or_default());
        let mut item = Item::new(
            "mail",
            row.get(0).map_err(SQL)?,
            title.into(),
            row.get::<_, String>(1).map_err(SQL)?,
            json!({"sender":sender,"subject":subject,"snippet":snippet}),
        );
        item.report.state =
            (!subject.trim().is_empty() && !sender.is_empty()).then(|| sender.into());
        section.items.push(item);
    }
    Ok(section)
}

fn optional(row: &Row<'_>, index: usize) -> Result<Option<String>, AppStorageError> {
    row.get(index).map_err(SQL)
}

fn omitted(row: &Row<'_>, index: usize) -> Result<u64, AppStorageError> {
    row.get::<_, u64>(index)
        .map(|total| total.saturating_sub(LIMIT as u64))
        .map_err(SQL)
}

fn string(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().into()
}
