//! Lessons and profile entries lose the evidence of a deleted chat, and go only
//! when no other support is left, known or unknown.
use super::script::{self, say};
use super::support::*;
use super::{chat, delete};
use crate::purged::purged;
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use butler_platform::sqlite;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const PROFILE: &str = "cognition/profile/profile.sqlite";
const LESSONS: &str = "cognition/feedback/lessons/general.json";

/// The first message of a chat and its conversation.
fn source(s: &Scenario, chat: &str) -> Result<(String, String), HarnessError> {
    let keys = chat_keys(s, chat)?;
    Ok(open(s, CONVERSATIONS)?.query_row(
        "SELECT m.id,m.session_id FROM conversation_messages m \
         JOIN conversation_bindings b ON b.conversation_session_id=m.session_id \
         WHERE b.external_session_id=?1 ORDER BY m.seq LIMIT 1",
        [&keys[1]],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

/// The work record id of a request message.
fn record(message: &str) -> String {
    let digest = format!("{:x}", Sha256::digest(message.as_bytes()));
    format!("r-{}", &digest[..12])
}

fn lesson(id: &str, situations: u32, evidence: &[(&(String, String), usize)]) -> Value {
    let evidence: Vec<Value> = evidence
        .iter()
        .map(|((message, conversation), line)| {
            json!({"record":record(message),"line":line,"kind":"U","date":"2026-10-20",
                "conversation":conversation})
        })
        .collect();
    json!({"id":id,"scope":"general","branch":"failure","when":"When asked","do":id,
        "example":"","state":"active","arm":"none","from_now_on":false,
        "situations":situations,"evidence":evidence,"created":"2026-10-20",
        "updated":"2026-10-20","last_supported":"2026-10-20"})
}

/// A stable entry resting on `refs`, `count` observations in all.
fn entry(db: &rusqlite::Connection, id: &str, refs: &[&str], count: u32) -> rusqlite::Result<()> {
    let observed: serde_json::Map<String, Value> = refs
        .iter()
        .map(|evidence| ((*evidence).to_owned(), json!("2026-10-20T00:00:00Z")))
        .collect();
    let payload = json!({"summary":id,"evidence_refs":refs,
        "evidence_observed_at":observed,"evidence_count":count});
    db.execute(
        "INSERT INTO stable_profile_entries VALUES(?1,'communication',?2,'high','inference',\
         '2026-10-20T00:00:00Z','2026-10-20T00:00:00Z')",
        [id, &payload.to_string()],
    )
    .map(drop)
}

/// Three lessons and three profile entries: from A alone, from A and B, and
/// from A with one more source that is not listed.
fn seed(s: &Scenario, a: &(String, String), b: &(String, String)) -> Result<(), HarnessError> {
    let lessons = s.sandbox.data.join(LESSONS);
    std::fs::create_dir_all(lessons.parent().unwrap_or(&s.sandbox.data))?;
    let items = json!([
        lesson("only-a", 1, &[(a, 0)]),
        lesson("both", 2, &[(a, 0), (b, 0)]),
        lesson("unknown", 2, &[(a, 0), (a, 1)]),
    ]);
    std::fs::write(
        lessons,
        json!({"v":1,"scope":"general","items":items}).to_string(),
    )?;
    let profile = s.sandbox.data.join(PROFILE);
    std::fs::create_dir_all(profile.parent().unwrap_or(&s.sandbox.data))?;
    let db = sqlite::open(profile)?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS stable_profile_entries(id TEXT PRIMARY KEY,\
           category TEXT NOT NULL,payload_json TEXT NOT NULL,confidence TEXT NOT NULL,\
           source_type TEXT NOT NULL,created_at TEXT NOT NULL,updated_at TEXT NOT NULL);
         CREATE TABLE IF NOT EXISTS profile_source_coverage(coverage_key TEXT PRIMARY KEY,\
           message_id TEXT NOT NULL,source_hash TEXT NOT NULL,part_id TEXT NOT NULL,\
           part_index INTEGER NOT NULL,scalar_pointer TEXT NOT NULL,byte_start INTEGER NOT NULL,\
           byte_end INTEGER NOT NULL,extractor_version TEXT NOT NULL,observed_at TEXT NOT NULL,\
           evidence_ref TEXT NOT NULL UNIQUE,disposition TEXT NOT NULL,failure_code TEXT,\
           usage_json TEXT,owner_pid INTEGER,owner_nonce TEXT,claimed_at TEXT,\
           updated_at TEXT NOT NULL);",
    )?;
    for (evidence, (message, _)) in [("a1", a), ("a2", a), ("a3", a), ("a4", a), ("b1", b)] {
        db.execute(
            "INSERT INTO profile_source_coverage(coverage_key,message_id,source_hash,part_id,\
             part_index,scalar_pointer,byte_start,byte_end,extractor_version,observed_at,\
             evidence_ref,disposition,updated_at) VALUES(?1,?2,'h','p',0,'/text',0,1,'v',\
             '2026-10-20T00:00:00Z',?1,'complete','2026-10-20T00:00:00Z')",
            [evidence, message],
        )?;
    }
    entry(&db, "only-a", &["a1"], 1)?;
    entry(&db, "both", &["a2", "b1"], 2)?;
    entry(&db, "unknown", &["a3", "a4"], 3)?;
    Ok(())
}

/// (id, situations, records) of the lessons left.
fn lessons(s: &Scenario) -> Result<Vec<(String, u64, Vec<String>)>, HarnessError> {
    let file: Value = serde_json::from_slice(&std::fs::read(s.sandbox.data.join(LESSONS))?)?;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    Ok(file["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let records = item["evidence"].as_array().into_iter().flatten();
            (
                text(&item["id"]),
                item["situations"].as_u64().unwrap_or_default(),
                records.map(|row| text(&row["record"])).collect(),
            )
        })
        .collect())
}

/// (id, evidence refs, observed refs, count) of the profile entries left.
fn entries(s: &Scenario) -> Result<Vec<Value>, HarnessError> {
    let db = sqlite::open(s.sandbox.data.join(PROFILE))?;
    let mut query = db.prepare("SELECT id,payload_json FROM stable_profile_entries ORDER BY id")?;
    let rows = query
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    rows.into_iter()
        .map(|(id, payload)| {
            let payload: Value = serde_json::from_str(&payload)?;
            let observed: Vec<&String> = payload["evidence_observed_at"]
                .as_object()
                .into_iter()
                .flat_map(|times| times.keys())
                .collect();
            Ok(json!([
                id,
                payload["evidence_refs"],
                observed,
                payload["evidence_count"]
            ]))
        })
        .collect()
}

#[tokio::test]
async fn purge_trims_what_was_learned_from_two_chats() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = script::setup("PURGE-LEARNED")?;
    crate::memory_fixture::initialize_empty(&setup.sandbox.data)?;
    let mut s = script::start(setup).await?;
    let a = chat(&s, "A").await?;
    let b = chat(&s, "B").await?;
    say(&s, &a, "Hello from the first chat.").await?;
    say(&s, &b, "Hello from the second chat.").await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    s.agent.terminate().await?;
    let (from_a, from_b) = (source(&s, &a)?, source(&s, &b)?);
    seed(&s, &from_a, &from_b)?;
    let record_b = record(&from_b.0);
    s.gw = s.agent.start_again().await?;

    delete(&s, &a).await?;
    purged(&s, &a).await?;
    assert_eq!(
        lessons(&s)?,
        [
            ("both".to_owned(), 1, vec![record_b]),
            ("unknown".to_owned(), 1, Vec::new()),
        ]
    );
    assert_eq!(
        entries(&s)?,
        [
            json!(["both", ["b1"], ["b1"], 1]),
            json!(["unknown", [], [], 1]),
        ]
    );

    delete(&s, &b).await?;
    purged(&s, &b).await?;
    assert_eq!(lessons(&s)?, [("unknown".to_owned(), 1, Vec::new())]);
    assert_eq!(entries(&s)?, [json!(["unknown", [], [], 1])]);
    s.finish().await
}
