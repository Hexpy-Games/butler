use super::deletion::{Route, authority, into_project, request, seed_authority};
use super::*;

#[tokio::test]
async fn clear_closes_a_pending_approval() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CLEAR-APPROVAL")?;
    schema(&setup.sandbox.data, true)?;
    let s = setup.start().await?;
    seed_authority(&s, "general", "retained")?;
    let archive = archived_id(&clear(&s, 200).await?);
    assert_eq!(row(&s, "retained")?, closed());
    seed_authority(&s, &archive, "late")?;
    let r =
        s.gw.patch(&format!("/sessions/{archive}"), json!({"archived":false}))
            .await?;
    assert_eq!(r.status, 200, "{r:?}");
    assert_eq!(row(&s, "late")?, closed());
    s.finish().await
}

fn row(s: &Scenario, id: &str) -> Result<(String, Option<String>), HarnessError> {
    Ok(authority(s)?.query_row(
        "SELECT decision, close_reason FROM btcc_authority_requests WHERE request_id=?1",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?)
}
fn open() -> (String, Option<String>) {
    ("pending".into(), None)
}
fn closed() -> (String, Option<String>) {
    ("pending".into(), Some("session_archived".into()))
}
fn keep_open(s: &Scenario) -> Result<(), HarnessError> {
    authority(s)?.execute_batch("CREATE TRIGGER keep_open BEFORE UPDATE OF close_reason ON btcc_authority_requests BEGIN SELECT RAISE(ABORT,'injected'); END;")?;
    Ok(())
}
fn release(s: &Scenario) -> Result<(), HarnessError> {
    authority(s)?.execute_batch("DROP TRIGGER keep_open")?;
    Ok(())
}
async fn assert_undecidable(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let r =
        s.gw.post(
            &format!("/authority-requests/retained/deny?session_id={chat}"),
            json!({}),
        )
        .await?;
    assert!(!(200..300).contains(&r.status), "{r:?}");
    assert_eq!(row(s, "retained")?, open());
    Ok(())
}
// `None` is clearing General; a route archives a chat of its own.
async fn finishes_later(route: Option<Route>) -> Result<(), HarnessError> {
    let setup = setup("CLEANUP-LATER")?;
    schema(&setup.sandbox.data, true)?;
    let mut s = setup.start().await?;
    let source = match route {
        None => "general".to_owned(),
        Some(_) => chat(&s).await?,
    };
    if matches!(route, Some(Route::ProjectArchive)) {
        into_project(&s, &source).await?;
    }
    seed_authority(&s, &source, "retained")?;
    keep_open(&s)?;
    let archive = match route {
        None => archived_id(&clear(&s, 200).await?),
        Some(route) => {
            let r = request(&s, &source, route).await?;
            assert_eq!(r.status, 200, "{route:?}: {r:?}");
            source
        }
    };
    assert_eq!(count(&s, "app_session_delete_cleanups")?, 1, "{route:?}");
    assert_undecidable(&s, &archive).await?;
    s.agent.terminate().await?;
    release(&s)?;
    s.gw = s.agent.start_again().await?;
    assert_eq!(row(&s, "retained")?, closed(), "{route:?}");
    assert_eq!(count(&s, "app_session_delete_cleanups")?, 0, "{route:?}");
    s.finish().await
}

#[tokio::test]
async fn failed_approval_cleanup_never_blocks_and_finishes_later() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for route in [
        None,
        Some(Route::Post),
        Some(Route::Patch),
        Some(Route::Plain),
        Some(Route::ProjectArchive),
    ] {
        finishes_later(route).await?;
    }
    Ok(())
}

#[tokio::test]
async fn unarchive_opens_while_an_old_approval_stays_unusable() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CLEANUP-REOPEN")?;
    schema(&setup.sandbox.data, true)?;
    let mut s = setup.start().await?;
    let session = chat(&s).await?;
    seed_authority(&s, &session, "retained")?;
    keep_open(&s)?;
    let r = request(&s, &session, Route::Post).await?;
    assert_eq!(r.status, 200, "{r:?}");
    seed_authority(&s, &session, "late")?;
    let r =
        s.gw.patch(&format!("/sessions/{session}"), json!({"archived":false}))
            .await?;
    assert_eq!(r.status, 200, "{r:?}");
    assert_undecidable(&s, &session).await?;
    release(&s)?;
    let (_, turn) = s.turn(&session, "Tools").await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    assert_eq!(row(&s, "retained")?, closed());
    assert_eq!(row(&s, "late")?, closed());
    assert_eq!(count(&s, "app_session_delete_cleanups")?, 0);
    seed_authority(&s, &session, "fresh")?;
    s.agent.terminate().await?;
    s.gw = s.agent.start_again().await?;
    assert_eq!(row(&s, "fresh")?, open());
    s.finish().await
}
