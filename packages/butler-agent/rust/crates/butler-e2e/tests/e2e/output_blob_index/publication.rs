use super::*;
use crate::idle_resources::writes::quiet_after_settle;

#[tokio::test]
async fn pruned_revision_blob_is_reclaimed() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("BLOB-PRUNE")?;
    schema(&setup.sandbox.data, false)?;
    seed(&setup.sandbox.data, "general", "keep", b"Shared", false)?;
    let s = setup.start().await?;
    completed(&s).await?;
    let owner = chat(&s).await?;
    std::fs::create_dir_all(s.sandbox.chat_folder(&owner)?.join("site"))?;
    let mut paths = Vec::new();
    for n in 0..6 {
        let body = format!("Revision {n}");
        std::fs::write(
            s.sandbox.chat_folder(&owner)?.join("site/index.html"),
            &body,
        )?;
        std::fs::write(
            s.sandbox.chat_folder(&owner)?.join("site/shared.txt"),
            b"Shared",
        )?;
        let (_, turn) = s.turn(&owner, "Again").await?;
        assert_eq!(turn["state"], "delivered");
        paths.push(
            s.sandbox
                .data
                .join("outputs/blobs")
                .join(&hash(body.as_bytes())[..2])
                .join(hash(body.as_bytes())),
        );
    }
    let unrelated = chat(&s).await?;
    delete(&s, &unrelated).await?;
    assert!(!paths[0].exists());
    for path in &paths[1..] {
        assert!(path.is_file(), "kept revision blob missing");
    }
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_blobs")?,
        7
    );
    content(&s, &hash(b"general\0keep"), "Shared").await?;
    s.finish().await
}

#[tokio::test]
async fn manifest_is_never_persisted_before_blob_rows() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("BLOB-ORDER")?;
    schema(&setup.sandbox.data, true)?;
    seed(&setup.sandbox.data, "general", "old", b"Old", true)?;
    db(&setup.sandbox.data)?.execute_batch("CREATE TRIGGER reject_protection BEFORE INSERT ON output_blobs BEGIN SELECT RAISE(ABORT,'protection failed'); END;")?;
    let s = setup.start().await?;
    std::fs::create_dir_all(s.sandbox.chat_folder("general")?.join("site"))?;
    std::fs::write(
        s.sandbox.chat_folder("general")?.join("site/index.html"),
        b"New",
    )?;
    s.turn("general", "Again").await?;
    let sha = hash(b"New");
    assert!(
        s.sandbox
            .data
            .join("outputs/blobs")
            .join(&sha[..2])
            .join(&sha)
            .is_file(),
        "publish did not stage the New blob"
    );
    let id = hash(b"general\0site");
    assert!(
        !s.sandbox
            .data
            .join(format!("outputs/manifests/{id}.json"))
            .exists(),
        "manifest committed without protected blob rows"
    );
    s.finish().await
}

#[tokio::test]
async fn completed_backfill_is_idle_for_sixty_seconds() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("BLOB-IDLE")?;
    schema(&setup.sandbox.data, false)?;
    let id = seed(&setup.sandbox.data, "general", "live", b"Live", false)?;
    let s = setup.start().await?;
    completed(&s).await?;
    crate::memory_fixture::settle(&s.sandbox.data).await?;
    let index = db(&s.sandbox.data)?;
    let (mut watch, version) = quiet_after_settle(
        &s.sandbox.data,
        Some(&s.gw),
        &[],
        async || Ok(index.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))?),
        Duration::from_secs(2),
    )
    .await?;
    watch.assert_unchanged();
    assert_eq!(
        index.query_row("PRAGMA data_version", [], |r| r.get::<_, i64>(0))?,
        version
    );
    content(&s, &id, "Live").await?;
    eprintln!("BLOB-IDLE 2 seconds: 0 App/index commits, 0 file writes");
    drop(index);
    s.finish().await
}

#[tokio::test]
async fn fresh_store_creates_clustered_schema_and_sha_index() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("BLOB-SCHEMA")?.start().await?;
    s.turn("general", "Publish").await?;
    let db = db(&s.sandbox.data)?;
    for table in ["output_blobs", "output_blob_sweep"] {
        let sql: String = db.query_row(
            "SELECT sql FROM sqlite_master WHERE name=?1",
            [table],
            |r| r.get(0),
        )?;
        assert!(sql.contains("WITHOUT ROWID"), "{sql}");
    }
    let key: Vec<(String, i64)> = db
        .prepare("PRAGMA table_info(output_blobs)")?
        .query_map([], |r| Ok((r.get(1)?, r.get(5)?)))?
        .collect::<Result<_, _>>()?;
    assert!(key.contains(&("output_id".into(), 1)), "{key:?}");
    assert!(key.contains(&("sha".into(), 2)), "{key:?}");
    assert_eq!(
        scalar(
            &s.sandbox.data,
            "SELECT count(*) FROM sqlite_master WHERE name='output_blobs_sha'"
        )?,
        1
    );
    drop(db);
    s.finish().await
}
