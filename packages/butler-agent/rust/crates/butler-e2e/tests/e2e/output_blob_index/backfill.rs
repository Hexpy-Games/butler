use super::*;

#[tokio::test]
async fn shared_blob_survives_delete_before_backfill() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("BLOB-LEGACY-SHARED")?;
    schema(&setup.sandbox.data, false)?;
    block_completion(&setup.sandbox.data)?;
    db(&setup.sandbox.data)?.execute_batch("CREATE TRIGGER block_cursor BEFORE UPDATE OF cursor ON output_blob_backfill BEGIN SELECT RAISE(ABORT,'hold batch'); END;")?;
    let mut s = setup.start().await?;
    let old = chat(&s).await?;
    let new = chat(&s).await?;
    s.agent.terminate().await?;
    let old_id = seed(&s.sandbox.data, &old, "old", b"Shared", false)?;
    db(&s.sandbox.data)?
        .execute_batch("DELETE FROM output_blobs; DELETE FROM output_blob_backfill; DROP INDEX IF EXISTS output_blobs_sha;")?;
    s.gw = s.agent.start_again().await?;
    assert_eq!(
        read_scalar(
            &s.sandbox.data,
            "SELECT count(*) FROM sqlite_master WHERE name='output_blobs_sha'"
        )
        .await?,
        0
    );
    // Publish through the public tool path while the old output has no rows.
    std::fs::create_dir_all(s.sandbox.chat_folder(&new)?.join("site"))?;
    std::fs::write(
        s.sandbox.chat_folder(&new)?.join("site/index.html"),
        b"Shared",
    )?;
    let (_, turn) = s.turn(&new, "Again").await?;
    assert_eq!(turn["state"], "delivered");
    let path = blob(&s.sandbox.data, b"Shared")?;
    delete(&s, &new).await?;
    assert!(path.is_file(), "incomplete backfill deleted shared data");
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_blob_sweep")?,
        1
    );
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT complete FROM output_blob_backfill")?,
        0
    );
    // Releasing the triggers requires a restart; migration does not poll.
    db(&s.sandbox.data)?
        .execute_batch("DROP TRIGGER block_complete; DROP TRIGGER block_cursor;")?;
    s.restart().await?;
    completed(&s).await?;
    assert_eq!(
        scalar(
            &s.sandbox.data,
            "SELECT count(*) FROM sqlite_master WHERE name='output_blobs_sha'"
        )?,
        1
    );
    content(&s, &old_id, "Shared").await?;
    delete(&s, &old).await?;
    assert!(!path.exists());
    s.finish().await
}

#[tokio::test]
async fn unindexed_session_delete_reclaims_after_backfill() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("BLOB-LEGACY-DELETE")?;
    schema(&setup.sandbox.data, false)?;
    // Abort the first batch: the session remains completely unindexed.
    db(&setup.sandbox.data)?.execute_batch("CREATE TRIGGER block_cursor BEFORE UPDATE OF cursor ON output_blob_backfill BEGIN SELECT RAISE(ABORT,'hold batch'); END;")?;
    let mut s = setup.start().await?;
    let owner = chat(&s).await?;
    s.agent.terminate().await?;
    seed(&s.sandbox.data, &owner, "delete", b"Unique", false)?;
    db(&s.sandbox.data)?.execute_batch("UPDATE output_blob_backfill SET complete=0,indexed=0;")?;
    s.gw = s.agent.start_again().await?;
    let path = blob(&s.sandbox.data, b"Unique")?;
    delete(&s, &owner).await?;
    assert!(path.exists());
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_blob_sweep")?,
        1
    );
    db(&s.sandbox.data)?.execute_batch("DROP TRIGGER block_cursor;")?;
    s.restart().await?;
    completed(&s).await?;
    assert!(!path.exists(), "unindexed deleted session leaked its blob");
    s.finish().await
}

#[tokio::test]
async fn unreadable_manifest_keeps_marker_unset_and_all_blobs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("BLOB-IO")?;
    schema(&setup.sandbox.data, false)?;
    seed(&setup.sandbox.data, "general", "live", b"Live", false)?;
    let orphan = blob(&setup.sandbox.data, b"Orphan")?;
    let path = setup
        .sandbox
        .data
        .join(format!("outputs/manifests/{}.json", hash(b"unreadable")));
    let unreadable = Unreadable::directory(path.clone())?;
    let mut s = setup.start().await?;
    // Wait for an observable production failure rather than racing the worker.
    tokio::time::timeout(Duration::from_secs(10), async {
        while !s.agent.logs().contains("output blob backfill failed") {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .map_err(|_| HarnessError("missing migration I/O diagnostic".into()))?;
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT complete FROM output_blob_backfill")?,
        0
    );
    assert!(orphan.exists());
    drop(unreadable);
    std::fs::remove_dir(path)?;
    s.restart().await?;
    completed(&s).await?;
    assert!(!orphan.exists());
    s.finish().await
}
