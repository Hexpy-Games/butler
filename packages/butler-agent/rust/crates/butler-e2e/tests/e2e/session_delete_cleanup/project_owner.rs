//! Project cleanup uses the same durable debt; committed failures close owners.
use super::*;
use crate::purged::purged;
use butler_e2e::e2e::security::AdminClient;
use std::collections::BTreeSet;

#[tokio::test]
async fn project_delete_cleanup_recovers_on_restart() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = setup("PROJECT-DELETE-CLEANUP")?.start().await?;
    let created =
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"Cleanup"}),
        )
        .await?;
    assert_eq!(created.status, 201, "{created:?}");
    let project = created.data()["project"]["id"].as_str().unwrap().to_owned();
    let mut fixtures = Vec::new();
    for _ in 0..2 {
        let created =
            s.gw.post("/sessions", json!({"kind":"project","project_id":project}))
                .await?;
        assert_eq!(created.status, 201, "{created:?}");
        let id = created.data()["session"]["id"].as_str().unwrap().to_owned();
        fixtures.push(inject_chat(&mut s, id).await?);
    }
    let reply =
        s.gw.delete(&format!("/projects/{project}?permanent=true"))
            .await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    let db = app(&s)?;
    assert_eq!(count(&db, "chats"), 1, "only general remains");
    assert_eq!(count(&db, "app_session_delete_cleanups"), 2);
    // The purge worker runs the cleanup steps after the reply.
    crate::rule_support::until(|| {
        fixtures.iter().all(|fixture| {
            !fixture.upload.exists() && !fixture.summary.exists() && !fixture.asset.exists()
        })
    })
    .await;
    for fixture in &fixtures {
        let (kind, hint): (String, String) = db.query_row(
            "SELECT kind,session_hint FROM app_session_delete_cleanups WHERE session_id=?1",
            [&fixture.chat],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        assert_eq!(kind, "delete");
        assert_eq!(hint, fixture.hint);
        assert!(!fixture.upload.exists(), "message-file sweep skipped");
        assert!(!fixture.summary.exists(), "continuity cleanup skipped");
        assert!(!fixture.asset.exists(), "asset sweep skipped");
    }
    assert_eq!(count(&*outputs(&s)?, "outputs"), 2);
    s.agent.terminate().await?;
    outputs(&s)?.execute_batch("DROP TRIGGER fail_delete")?;
    s.gw = s.agent.start_again().await?;
    // Chats are purged one at a time, and `recovered` expects no receipt left.
    for fixture in &fixtures {
        purged(&s, &fixture.chat).await?;
    }
    for fixture in &fixtures {
        recovered(&s, fixture).await?;
    }
    s.finish().await
}

#[tokio::test]
async fn project_permanent_delete_announces_each_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PROJECT-DELETE-EVENTS")?.start().await?;
    let created =
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"Events"}),
        )
        .await?;
    assert_eq!(created.status, 201, "{created:?}");
    let project = created.data()["project"]["id"].as_str().unwrap().to_owned();
    let mut chat_ids = BTreeSet::new();
    for _ in 0..2 {
        let created =
            s.gw.post("/sessions", json!({"kind":"project","project_id":project}))
                .await?;
        assert_eq!(created.status, 201, "{created:?}");
        chat_ids.insert(created.data()["session"]["id"].as_str().unwrap().to_owned());
    }
    let reply =
        s.gw.delete(&format!("/projects/{project}?permanent=true"))
            .await?;
    assert_eq!(reply.status, 200, "{reply:?}");

    let announced_ids: BTreeSet<_> =
        s.gw.events_since(0)
            .await?
            .iter()
            .filter(|event| event["type"] == "session.permanently_deleted")
            .map(|event| {
                event["payload"]["session"]["id"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
    assert_eq!(announced_ids, chat_ids);
    s.finish().await
}

#[tokio::test]
async fn failed_cleanup_still_closes_owner() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for permanent in [true, false] {
        let mut s = setup("FAILED-CLEANUP-OWNER")?.start().await?;
        let fixture = inject(&mut s).await?;
        let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
        let job = serve(&s, &fixture.chat).await?;
        let mut host = reqwest::Client::new()
            .get(format!("{}/internal/browser-host", admin.gw.base))
            .bearer_auth(&admin.gw.token)
            .header("x-butler-admin", &admin.admin)
            .send()
            .await?;
        assert_eq!(host.status(), 200);
        let snapshot = admin.send(reqwest::Method::POST, "/internal/browser-host/events",
            Some(json!({"tabs":[{"id":"cleanup-tab","owner":format!("conversation:{}", fixture.chat),"profile":"signed_out","epoch":1,"holder":"agent","url":"https://example.com/"}]})), &[]).await?;
        assert_eq!(snapshot.status, 200);
        app(&s)?.execute_batch("CREATE TRIGGER refuse_mutation BEFORE UPDATE ON chats BEGIN SELECT RAISE(ABORT,'injected'); END; CREATE TRIGGER refuse_delete BEFORE DELETE ON chats BEGIN SELECT RAISE(ABORT,'injected'); END;")?;
        let path = if permanent {
            format!("/sessions/{}?permanent=true", fixture.chat)
        } else {
            format!("/sessions/{}/archive", fixture.chat)
        };
        let refused = if permanent {
            s.gw.delete(&path).await?
        } else {
            s.gw.post(&path, json!({})).await?
        };
        assert_eq!(refused.status, 500, "{refused:?}");
        assert_eq!(
            liveness(job),
            Liveness::Running,
            "pre-commit failure closed owner"
        );
        app(&s)?.execute_batch("DROP TRIGGER refuse_mutation; DROP TRIGGER refuse_delete;")?;
        let reply = if permanent {
            s.gw.delete(&path).await?
        } else {
            s.gw.post(&path, json!({})).await?
        };
        let (status, pending) = if permanent { (200, 1) } else { (200, 0) };
        assert_eq!(reply.status, status, "{reply:?}");
        assert_eq!(count(&*app(&s)?, "app_session_delete_cleanups"), pending);
        let notice = owner_notice(&mut host).await?;
        assert_eq!(notice["session"], fixture.chat);
        assert!(
            stopped(job).await,
            "committed cleanup failure left the job running (permanent={permanent})"
        );
        s.finish().await?;
    }
    Ok(())
}

pub(super) async fn owner_notice(
    host: &mut reqwest::Response,
) -> Result<serde_json::Value, HarnessError> {
    tokio::time::timeout(Duration::from_secs(8), async {
        let mut buffer = String::new();
        loop {
            if let Some(end) = buffer.find("\n\n") {
                let event = buffer[..end].to_owned();
                buffer.drain(..end + 2);
                if let Some(data) = event.lines().find_map(|line| line.strip_prefix("data: ")) {
                    let frame: serde_json::Value = serde_json::from_str(data)?;
                    if frame["op"] == "owner.closed" {
                        return Ok(frame);
                    }
                }
            } else {
                let bytes = host.chunk().await?.expect("host connected");
                buffer.push_str(std::str::from_utf8(&bytes).unwrap());
            }
        }
    })
    .await
    .expect("committed failure must send owner.closed")
}
