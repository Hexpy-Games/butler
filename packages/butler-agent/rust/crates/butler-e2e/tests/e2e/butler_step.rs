//! A step Butler posts on its own, and what memory keeps of a conversation.
#![allow(dead_code, reason = "shared by several E2E test binaries")]
#![allow(clippy::unwrap_used, reason = "test assertions")]
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use butler_turn::conversation::{
    ConversationOriginKind, ConversationRole, ConversationSourceReader, ReadCognitionMessagesInput,
    decode_message_scalars,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

/// Lets Butler post an accepted step, written from `outside` text or not, until it ends or asks.
pub(crate) async fn step(
    s: &Scenario,
    chat: &str,
    text: &str,
    outside: bool,
) -> Result<Value, HarnessError> {
    let id = format!("step-{}", text.split(' ').next().unwrap_or_default());
    let db = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    db.execute(
        "INSERT INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,created_at,bypass_quiet_hours) \
         VALUES(?1,?2,'pattern_run',?1,?3,?4,'held','2026-10-27T12:00:00Z',1)",
        rusqlite::params![id, chat, text, json!({"outside":outside}).to_string()],
    )?;
    // A new schedule makes Butler look at what it has to post.
    let made = s
        .gw
        .post(
            "/automations",
            json!({"title":"Later","prompt_body":"Later","target_session_id":"general","interval_seconds":86400}),
        )
        .await?;
    assert_eq!(made.status, 201, "{}", made.text);
    let deadline = Instant::now() + Duration::from_secs(30);
    let turn: String = loop {
        let found = db.query_row(
            "SELECT t.id FROM turns t JOIN app_initiated_messages i ON i.id=?1 AND i.state='posted' \
             WHERE t.chat_id=?2 ORDER BY t.rowid DESC LIMIT 1",
            [&id, chat],
            |row| row.get(0),
        );
        if let Ok(turn) = found {
            break turn;
        }
        assert!(Instant::now() < deadline, "the step was not posted");
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    s.gw.wait_turn(
        chat,
        &turn,
        &["failed", "delivered", "waiting_for_form"],
        Duration::from_secs(30),
    )
    .await
}

/// The text of every message memory keeps: only what the user typed or was told.
pub(crate) fn memory_text(s: &Scenario) -> String {
    let reader =
        ConversationSourceReader::open(&s.sandbox.data.join("runtime/conversation-store.sqlite"))
            .unwrap();
    let text = reader
        .read_cognition_messages(&ReadCognitionMessagesInput {
            roles: vec![ConversationRole::User, ConversationRole::Assistant],
            include_compacted: true,
            ..ReadCognitionMessagesInput::default()
        })
        .unwrap()
        .iter()
        .filter(|m| {
            matches!(
                m.message.origin_kind,
                ConversationOriginKind::UserInput | ConversationOriginKind::AssistantPublic
            )
        })
        .flat_map(decode_message_scalars)
        .map(|s| s.text)
        .collect::<Vec<_>>()
        .join("\n");
    reader.close().unwrap();
    text
}
