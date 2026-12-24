//! Project deletion closes committed chat owners even when cleanup fails.
use super::*;
use butler_e2e::e2e::security::AdminClient;

#[tokio::test]
async fn project_delete_closes_job_owner() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    check_project_owner(false).await
}

#[tokio::test]
async fn project_delete_failed_cleanup_closes_job_owner() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    check_project_owner(true).await
}

async fn check_project_owner(fail_cleanup: bool) -> Result<(), HarnessError> {
    let mut s = setup("PROJECT-DELETE-OWNER")?.start().await?;
    let created =
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"Cleanup"}),
        )
        .await?;
    assert_eq!(created.status, 201, "{created:?}");
    let project = created.data()["project"]["id"].as_str().unwrap().to_owned();
    let created =
        s.gw.post("/sessions", json!({"kind":"project","project_id":project}))
            .await?;
    assert_eq!(created.status, 201, "{created:?}");
    let chat = created.data()["session"]["id"].as_str().unwrap().to_owned();
    let fixture = inject_chat(&mut s, chat).await?;
    if !fail_cleanup {
        outputs(&s)?.execute_batch("DROP TRIGGER fail_delete")?;
    }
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
        Some(json!({"tabs":[{"id":"project-tab","owner":format!("conversation:{}", fixture.chat),"profile":"signed_out","epoch":1,"holder":"agent","url":"https://example.com/"}]})), &[]).await?;
    assert_eq!(snapshot.status, 200);
    app(&s)?.execute_batch("CREATE TRIGGER refuse_delete BEFORE DELETE ON chats BEGIN SELECT RAISE(ABORT,'injected'); END;")?;
    let path = format!("/projects/{project}?permanent=true");
    let refused = s.gw.delete(&path).await?;
    assert_eq!(refused.status, 500, "{refused:?}");
    assert_eq!(
        liveness(job),
        Liveness::Running,
        "pre-commit failure closed owner"
    );
    app(&s)?.execute_batch("DROP TRIGGER refuse_delete")?;
    let reply = s.gw.delete(&path).await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    assert_eq!(
        app(&s)?.query_row(
            "SELECT count(*) FROM projects WHERE id=?1",
            [&project],
            |r| r.get::<_, i64>(0)
        )?,
        0
    );
    if !fail_cleanup {
        purged(&s, &fixture.chat).await?;
    }
    assert_eq!(
        count(&*app(&s)?, "app_session_delete_cleanups"),
        i64::from(fail_cleanup)
    );
    let notice = project_owner::owner_notice(&mut host).await?;
    assert_eq!(notice["session"], fixture.chat);
    assert!(
        stopped(job).await,
        "committed project delete left the job running"
    );
    s.finish().await
}
