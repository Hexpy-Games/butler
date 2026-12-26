//! Archiving keeps published pages; older archive debt never collects them.
use super::*;

#[derive(Clone, Copy, Debug)]
enum Archive {
    Post,
    Patch,
    Delete,
}

const ROUTES: [Archive; 3] = [Archive::Post, Archive::Patch, Archive::Delete];

async fn archive(s: &Scenario, chat: &str, route: Archive) -> Result<(), HarnessError> {
    let path = format!("/sessions/{chat}");
    let reply = match route {
        Archive::Post => s.gw.post(&format!("{path}/archive"), json!({})).await?,
        Archive::Patch => s.gw.patch(&path, json!({"archived":true})).await?,
        Archive::Delete => s.gw.delete(&path).await?,
    };
    assert_eq!(reply.status, 200, "{route:?}: {reply:?}");
    Ok(())
}

#[tokio::test]
async fn older_archive_records_never_collect_outputs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    enum ChatState {
        Live,
        Archived,
        Missing,
    }
    for state in [ChatState::Live, ChatState::Archived, ChatState::Missing] {
        let mut s = setup("ARCHIVE-CLEANUP-STALE")?.start().await?;
        let fixture = inject(&mut s).await?;
        s.agent.terminate().await?;
        outputs(&s)?.execute_batch("DROP TRIGGER fail_delete")?;
        let db = app(&s)?;
        match state {
            ChatState::Live => {}
            ChatState::Archived => {
                db.execute("UPDATE chats SET archived=1 WHERE id=?1", [&fixture.chat])?;
            }
            ChatState::Missing => {
                db.execute("DELETE FROM chats WHERE id=?1", [&fixture.chat])?;
            }
        }
        db.execute(
            "INSERT INTO app_session_delete_cleanups(session_id,kind) VALUES(?1,'archive')",
            [&fixture.chat],
        )?;
        s.gw = s.agent.start_again().await?;
        assert_eq!(count(&*outputs(&s)?, "outputs"), 1);
        assert!(
            s.sandbox
                .data
                .join("outputs/manifests")
                .join(format!("{}.json", fixture.output))
                .exists()
        );
        assert_eq!(count(&*app(&s)?, "app_session_delete_cleanups"), 0);
        s.finish().await?;
    }
    Ok(())
}

#[tokio::test]
async fn archive_keeps_published_pages() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for route in ROUTES {
        let mut s = setup("ARCHIVE-KEEPS-PAGES")?.start().await?;
        let chat = chat(&s).await?;
        for prompt in ["Publish", "Fix"] {
            let (_, turn) = s.turn(&chat, prompt).await?;
            assert_eq!(turn["state"], "delivered", "{turn}");
        }
        let db = outputs(&s)?;
        let output: String =
            db.query_row("SELECT id FROM outputs WHERE session=?1", [&chat], |row| {
                row.get(0)
            })?;
        let root = s.sandbox.data.join("outputs");
        let path = root.join("manifests").join(format!("{output}.json"));
        let manifest = std::fs::read(&path)?;
        let parsed: serde_json::Value = serde_json::from_slice(&manifest)?;
        let revisions = parsed["revisions"].as_array().unwrap();
        assert_eq!(revisions.len(), 2);

        archive(&s, &chat, route).await?;
        page_kept(&s, &output, &manifest).await?;
        s.agent.terminate().await?;
        s.gw = s.agent.start_again().await?;
        page_kept(&s, &output, &manifest).await?;
        let reply =
            s.gw.patch(&format!("/sessions/{chat}"), json!({"archived":false}))
                .await?;
        assert_eq!(reply.status, 200, "{reply:?}");
        page_kept(&s, &output, &manifest).await?;

        let reply =
            s.gw.delete(&format!("/sessions/{chat}?permanent=true"))
                .await?;
        assert_eq!(reply.status, 200, "{reply:?}");
        let remaining: i64 = db.query_row(
            "SELECT count(*) FROM outputs WHERE session=?1",
            [&chat],
            |row| row.get(0),
        )?;
        assert_eq!(remaining, 0);
        assert!(!path.exists());
        for revision in revisions {
            for sha in revision["files"].as_object().unwrap().values() {
                let sha = sha.as_str().unwrap();
                assert!(!root.join("blobs").join(&sha[..2]).join(sha).exists());
            }
        }
        s.finish().await?;
    }
    Ok(())
}

async fn page_kept(s: &Scenario, output: &str, manifest: &[u8]) -> Result<(), HarnessError> {
    let root = s.sandbox.data.join("outputs");
    let path = root.join("manifests").join(format!("{output}.json"));
    assert_eq!(std::fs::read(path)?, manifest);
    let parsed: serde_json::Value = serde_json::from_slice(manifest)?;
    for revision in parsed["revisions"].as_array().unwrap() {
        for sha in revision["files"].as_object().unwrap().values() {
            let sha = sha.as_str().unwrap();
            assert!(root.join("blobs").join(&sha[..2]).join(sha).is_file());
        }
    }
    let view = s.gw.get(&format!("/outputs/{output}/view")).await?;
    assert_eq!(view.status, 200);
    let response = reqwest::get(view.data()["url"].as_str().unwrap()).await?;
    assert_eq!(response.status(), 200);
    assert!(response.text().await?.contains("Fixed"));
    let library = s.gw.get("/library?kind=output").await?;
    assert_eq!(library.status, 200);
    let item_id = format!("output-{output}");
    assert!(
        library.data()["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == item_id)
    );
    Ok(())
}

#[tokio::test]
async fn next_archive_recovers_previous_cleanup() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    tokio::try_join!(
        next_archive_recovers(Archive::Post),
        next_archive_recovers(Archive::Patch),
        next_archive_recovers(Archive::Delete)
    )?;
    Ok(())
}

async fn next_archive_recovers(route: Archive) -> Result<(), HarnessError> {
    let mut s = setup("ARCHIVE-CLEANUP-CHANGE")?.start().await?;
    let fixture = inject(&mut s).await?;
    fail_delete(&s, &fixture).await?;
    outputs(&s)?.execute_batch("DROP TRIGGER fail_delete")?;
    let other = chat(&s).await?;
    archive(&s, &other, route).await?;
    recovered(&s, &fixture).await?;
    s.finish().await?;
    Ok(())
}
