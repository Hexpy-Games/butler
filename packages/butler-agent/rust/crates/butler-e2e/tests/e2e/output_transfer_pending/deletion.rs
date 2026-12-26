use super::*;

pub(super) fn collected(
    s: &Scenario,
    archive: &str,
    ids: &[&str],
    bodies: &[&[u8]],
) -> Result<(), HarnessError> {
    for table in ["outputs", "output_refs"] {
        let count: i64 = db(&s.sandbox.data)?.query_row(
            &format!("SELECT count(*) FROM {table} WHERE session=?1"),
            [archive],
            |r| r.get(0),
        )?;
        assert_eq!(count, 0, "{table} still names archive");
    }
    for table in ["outputs", "output_refs"] {
        let count: i64 = db(&s.sandbox.data)?.query_row(
            &format!("SELECT count(*) FROM {table} WHERE session='general'"),
            [],
            |r| r.get(0),
        )?;
        assert_eq!(count, 0, "{table} still names general");
    }
    assert_eq!(count(s, "app_output_transfers")?, 1);
    assert_eq!(count(s, "app_session_delete_cleanups")?, 0);
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_blobs")?,
        0
    );
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_blob_sweep")?,
        0
    );
    assert!(!markers(&s.sandbox.data, archive).exists());
    for id in ids {
        assert!(!manifest(&s.sandbox.data, id).exists());
    }
    for body in bodies {
        let sha = hash(body);
        assert!(
            !s.sandbox
                .data
                .join("outputs/blobs")
                .join(&sha[..2])
                .join(sha)
                .exists()
        );
    }
    Ok(())
}
pub(super) fn authority(s: &Scenario) -> Result<sqlite::Connection, HarnessError> {
    Ok(sqlite::open(
        s.sandbox.data.join("agent-runtime/btcc.sqlite"),
    )?)
}
pub(super) fn seed_authority(
    s: &Scenario,
    archive: &str,
    request: &str,
) -> Result<(), HarnessError> {
    let hint: String = app(s)?.query_row(
        "SELECT COALESCE(runtime_session_hint,'butler/app-'||id) FROM chats WHERE id=?1",
        [archive],
        |r| r.get(0),
    )?;
    authority(s)?.execute("INSERT INTO btcc_authority_requests(request_id,request_ref,identity_sha256,owner_session_id,source_session_id,source_turn_id,source_work_id,workspace_path,plan_revision_id,action_key,authority_generation,capability,normalized_target,normalized_input_json,model_ref,reasoning_effort,category,reason,executable,command_count,decision,allow_scope,schedule_client_message_id,schedule_input_text,outcome,created_at,updated_at)
      VALUES(?2,?2,?2,?1,?1,?2,?2,'',?2,?2,1,'run_command',?2,'{}','custom/stub','low','command',?2,'run_command',1,'pending','once',?2,'','pending','2026-01-01','2026-01-01')", [hint.as_str(), request])?;
    Ok(())
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Route {
    Permanent,
    Plain,
    Post,
    Patch,
    Project,
    ProjectPlain,
    ProjectArchive,
}
pub(super) async fn request(
    s: &Scenario,
    archive: &str,
    route: Route,
) -> Result<butler_e2e::e2e::gateway::Reply, HarnessError> {
    let path = format!("/sessions/{archive}");
    match route {
        Route::Permanent => s.gw.delete(&format!("{path}?permanent=true")).await,
        Route::Plain => s.gw.delete(&path).await,
        Route::Post => s.gw.post(&format!("{path}/archive"), json!({})).await,
        Route::Patch => s.gw.patch(&path, json!({"archived":true})).await,
        Route::Project | Route::ProjectPlain | Route::ProjectArchive => {
            let project: String =
                app(s)?.query_row("SELECT project_id FROM chats WHERE id=?1", [archive], |r| {
                    r.get(0)
                })?;
            let path = format!("/projects/{project}");
            match route {
                Route::ProjectPlain => s.gw.delete(&path).await,
                Route::ProjectArchive => s.gw.post(&format!("{path}/archive"), json!({})).await,
                _ => s.gw.delete(&format!("{path}?permanent=true")).await,
            }
        }
    }
}
// Move a live chat into a new scratch project.
pub(super) async fn into_project(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    butler_e2e::e2e::fixtures::default_project_folder(s).await?;
    let r =
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"Transfer"}),
        )
        .await?;
    assert_eq!(r.status, 201, "{r:?}");
    let project = r.data()["project"]["id"].as_str().unwrap().to_owned();
    let navigation = s.gw.get("/navigation").await?;
    let moved =
        s.gw.post(
            "/space/relocations",
            json!({
                "operationId":"transfer-relocation", "sessionId":chat,
                "expectedRevision":navigation.data()["space"]["revision"],
                "targetKey":format!("p:{project}"), "position":"inside"
            }),
        )
        .await?;
    assert_eq!(moved.status, 200, "{moved:?}");
    Ok(())
}
fn closed_reason(s: &Scenario) -> Result<Option<String>, HarnessError> {
    Ok(authority(s)?.query_row(
        "SELECT close_reason FROM btcc_authority_requests WHERE request_id='retained'",
        [],
        |r| r.get(0),
    )?)
}
async fn removes(route: Route) -> Result<(), HarnessError> {
    let setup = setup("TRANSFER-DELETE")?;
    schema(&setup.sandbox.data, true)?;
    let mut s = setup.start().await?;
    let (id, bytes, obstacle, archive) = blocked(&mut s).await?;
    let collects = matches!(route, Route::Permanent | Route::Project);
    let in_project = matches!(
        route,
        Route::Project | Route::ProjectPlain | Route::ProjectArchive
    );
    if !matches!(route, Route::Permanent) {
        // Archived chats can be unarchived then relocated into a project.
        let r =
            s.gw.patch(&format!("/sessions/{archive}"), json!({"archived":false}))
                .await?;
        assert_eq!(r.status, 200, "{r:?}");
    }
    if in_project {
        into_project(&s, &archive).await?;
    }
    seed_authority(&s, &archive, "retained")?;
    let mut held = Some((bytes, obstacle));
    if collects && let Some((bytes, obstacle)) = held.take() {
        restore(&s, &id, bytes, obstacle)?;
    }
    let r = request(&s, &archive, route).await?;
    assert_eq!(r.status, 200, "{route:?}: {r:?}");
    if collects {
        purged(&s, &archive).await?;
        collected(&s, &archive, &[&id], &[b"Retained output"])?;
        // The purge removes the approval with the chat: it cannot be decided.
        let approvals: i64 = authority(&s)?.query_row(
            "SELECT count(*) FROM btcc_authority_requests WHERE request_id='retained'",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(approvals, 0);
    } else {
        let archived: bool = app(&s)?.query_row(
            "SELECT archived=1 FROM chats WHERE id=?1",
            [&archive],
            |r| r.get(0),
        )?;
        assert!(archived);
        if in_project {
            let archived: bool = app(&s)?.query_row(
                "SELECT p.archived=1 FROM chats c JOIN projects p ON p.id=c.project_id WHERE c.id=?1",
                [&archive], |r| r.get(0))?;
            assert!(archived);
        }
        assert_eq!(listed(&s, &archive).await?, [id.as_str()]);
        assert_eq!(count(&s, "app_session_delete_cleanups")?, 0);
        assert_eq!(closed_reason(&s)?.as_deref(), Some("session_archived"));
    }
    if let Some((bytes, obstacle)) = held {
        restore(&s, &id, bytes, obstacle)?;
        content(&s, &id, "Retained output").await?;
    }
    s.finish().await
}
#[tokio::test]
async fn plain_works_with_an_unreadable_output() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    removes(Route::Plain).await
}
#[tokio::test]
async fn post_works_with_an_unreadable_output() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    removes(Route::Post).await
}
#[tokio::test]
async fn patch_works_with_an_unreadable_output() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    removes(Route::Patch).await
}
#[tokio::test]
async fn project_plain_works_with_an_unreadable_output() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    removes(Route::ProjectPlain).await
}
#[tokio::test]
async fn project_archive_works_with_an_unreadable_output() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    removes(Route::ProjectArchive).await
}
#[tokio::test]
async fn permanent_collects_the_outputs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    removes(Route::Permanent).await
}
#[tokio::test]
async fn project_collects_the_outputs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    removes(Route::Project).await
}
