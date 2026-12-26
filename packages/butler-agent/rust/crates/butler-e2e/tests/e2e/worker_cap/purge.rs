//! Deleting a chat that delegated removes its Steward and Workers, not another's.
use super::*;
use crate::purge_support::{APP, BTCC, CONVERSATIONS, holders, keyed, needle, open, strings};
use crate::purged::purged;

fn hint(s: &Scenario, chat: &str) -> Result<String, HarnessError> {
    Ok(open(s, APP)?.query_row(
        "SELECT COALESCE(runtime_session_hint,'butler/app-'||id) FROM chats WHERE id=?1",
        [chat],
        |row| row.get(0),
    )?)
}

/// The chat's runtime session and every session delegated below it.
fn tree(s: &Scenario, hint: &str) -> Result<Vec<String>, HarnessError> {
    strings(
        &*open(s, BTCC)?,
        "WITH RECURSIVE t(id) AS (SELECT ?1 UNION SELECT r.child_session_id \
         FROM btcc_session_relations r JOIN t ON r.parent_session_id=t.id) SELECT id FROM t",
        hint,
    )
}

/// Turn and conversation rows of `keys`, the relation rows aside.
fn rows(s: &Scenario, keys: &[String]) -> Result<String, HarnessError> {
    let mut turns = keyed(&*open(s, BTCC)?, keys)?;
    turns.remove("btcc_session_relations");
    let mut conversations = keyed(&*open(s, CONVERSATIONS)?, keys)?;
    // The change feed memory reads holds ids, among them those of removals.
    conversations.remove("conversation_source_changes");
    Ok(format!("{turns:?} {conversations:?}"))
}

fn keys(s: &Scenario, sessions: &[String]) -> Result<Vec<String>, HarnessError> {
    let mut keys = sessions.to_vec();
    for session in sessions {
        keys.extend(strings(
            &*open(s, CONVERSATIONS)?,
            "SELECT conversation_session_id FROM conversation_bindings WHERE external_session_id=?1",
            session,
        )?);
        keys.extend(strings(
            &*open(s, BTCC)?,
            "SELECT turn_id FROM btcc_turns WHERE session_id=?1",
            session,
        )?);
    }
    Ok(keys)
}

/// (relation, title, role, worker id) of the relations below `sessions`.
fn relations(s: &Scenario, sessions: &[String]) -> Result<Vec<[Option<String>; 4]>, HarnessError> {
    let db = open(s, BTCC)?;
    let mut query = db.prepare(
        "SELECT relation_id,safe_title,activity_role,activity_worker_id FROM btcc_session_relations \
         WHERE parent_session_id IN (SELECT value FROM json_each(?1)) ORDER BY relation_id",
    )?;
    let rows = query
        .query_map([json!(sessions).to_string()], |row| {
            Ok([row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?])
        })?
        .collect::<Result<_, _>>()?;
    Ok(rows)
}

/// Waits until no turn is live and each chat has reported its delegated result.
async fn settled(s: &Scenario, chats: &[&str]) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let live: i64 = open(s, BTCC)?.query_row(
            "SELECT count(*) FROM btcc_turns WHERE semantic_state IN ('admitted','delivery_committed')",
            [],
            |row| row.get(0),
        )?;
        let mut reported = true;
        for chat in chats {
            let turns = s.gw.turns(chat).await?;
            reported &= turns.len() >= 2 && turns.iter().all(|turn| turn["state"] == "delivered");
        }
        if live == 0 && reported {
            return Ok(());
        }
        assert!(Instant::now() < deadline, "{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// `work_model.changed` events the App still holds for any of `sessions`.
fn work_events(s: &Scenario, sessions: &[String]) -> Result<i64, HarnessError> {
    Ok(open(s, APP)?.query_row(
        "SELECT count(*) FROM events WHERE type='work_model.changed' \
         AND json_extract(payload_json,'$.session_id') IN (SELECT value FROM json_each(?1))",
        [json!(sessions).to_string()],
        |row| row.get(0),
    )?)
}

async fn activity(s: &Scenario) -> Result<String, HarnessError> {
    let reply = s.gw.get("/worker-activity?include_history=true").await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    Ok(reply.data()["workers"].to_string())
}

#[tokio::test]
async fn purge_removes_the_worker_tree_only() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, script, server) = setup("PURGE-WORKERS", 2).await?;
    script
        .delegate_once
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let text = needle();
    let mut chats = Vec::new();
    for request in [
        format!("Verify batch red {text}"),
        "Verify batch blue".to_owned(),
    ] {
        let created = s.gw.post("/sessions", json!({"kind":"chat"})).await?;
        let chat = created.data()["session"]["id"].as_str().unwrap().to_owned();
        s.gw.say(&chat, &request).await?;
        chats.push(chat);
    }
    let [a, b] = [chats[0].as_str(), chats[1].as_str()];
    let (_, workers_a) = workers(&s, a, 2).await?;
    let (_, workers_b) = workers(&s, b, 2).await?;
    started(&script, 4).await;
    for key in ["red-0", "red-1", "blue-0", "blue-1"] {
        script.release(key);
    }
    for row in workers_a.iter().chain(&workers_b) {
        closed(&s, row["session_id"].as_str().unwrap()).await?;
    }
    settled(&s, &[a, b]).await?;

    let tree_a = tree(&s, &hint(&s, a)?)?;
    let tree_b = tree(&s, &hint(&s, b)?)?;
    assert_eq!((tree_a.len(), tree_b.len()), (4, 4));
    let keys_a = keys(&s, &tree_a)?;
    let keys_b = keys(&s, &tree_b)?;
    let rows_b = rows(&s, &keys_b)?;
    // The runtime sessions below the chat have their own events, not only its own.
    assert!(
        work_events(&s, &tree_a[1..])? > 0,
        "no work event to remove"
    );
    let relations_a = relations(&s, &tree_a)?;
    let relations_b = relations(&s, &tree_b)?;
    let shown = activity(&s).await?;
    let ids = |relations: &[[Option<String>; 4]]| -> Vec<String> {
        relations.iter().filter_map(|row| row[0].clone()).collect()
    };
    // The activity list names a relation by its worker id.
    let listed = |relations: &[[Option<String>; 4]]| -> Vec<String> {
        relations.iter().filter_map(|row| row[3].clone()).collect()
    };
    // Only a chat's own Stewards are on that list, not their Workers.
    let stewards_a = listed(&relations(&s, &tree_a[..1])?);
    let stewards_b = listed(&relations(&s, &tree_b[..1])?);
    assert_eq!((stewards_a.len(), stewards_b.len()), (1, 1));
    for id in stewards_a.iter().chain(&stewards_b) {
        assert!(shown.contains(id.as_str()), "{id} is not listed: {shown}");
    }

    let reply =
        s.gw.delete(&format!("/sessions/{a}?permanent=true"))
            .await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    purged(&s, a).await?;
    assert_eq!(rows(&s, &keys_a)?, "{} {}");
    assert_eq!(work_events(&s, &tree_a)?, 0);
    assert_eq!(rows(&s, &keys_b)?, rows_b);
    let kept = relations(&s, &tree_a)?;
    assert_eq!(ids(&kept), ids(&relations_a));
    for [_, title, role, worker] in &kept {
        assert_eq!(title.as_deref(), Some(""));
        assert!(role.is_some() && worker.is_some(), "{kept:?}");
    }
    assert_eq!(relations(&s, &tree_b)?, relations_b);
    let shown = activity(&s).await?;
    for id in listed(&relations_a) {
        assert!(!shown.contains(&id), "{id} is still listed: {shown}");
    }
    for id in stewards_b {
        assert!(shown.contains(&id), "{id} left the list: {shown}");
    }
    s.agent.terminate().await?;
    assert_eq!(
        holders(&s.sandbox.data, &text)?,
        [] as [std::path::PathBuf; 0]
    );
    s.gw = s.agent.start_again().await?;
    assert_eq!(relations(&s, &tree_a)?, kept);
    assert_eq!(relations(&s, &tree_b)?, relations_b);
    s.finish().await?;
    server.abort();
    Ok(())
}
