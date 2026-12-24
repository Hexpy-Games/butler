use super::*;
use std::time::Instant;

// On-disk legacy store, without paying one SQLite transaction per fixture.
pub(super) fn legacy_manifests(data: &Path, count: usize) -> Result<(), HarnessError> {
    let dir = data.join("outputs/manifests");
    std::fs::create_dir_all(&dir)?;
    for n in 0..count {
        let id = hash(format!("legacy-{n}").as_bytes());
        let files: serde_json::Map<String, serde_json::Value> = (0..4)
            .map(|file| {
                (
                    format!("{file}.txt"),
                    json!(hash(format!("{n}-{file}").as_bytes())),
                )
            })
            .collect();
        std::fs::write(
            dir.join(format!("{id}.json")),
            serde_json::to_vec(&json!({
                "kind":"file", "output_id":id, "session_id":"general", "message_id":id,
                "turn_id":id, "title":"Legacy", "revisions":[{"revision":1,
                    "entry":"0.txt", "files":files, "size_bytes":4,
                    "created_at":"2026-01-01T00:00:00Z"}]
            }))?,
        )?;
    }
    Ok(())
}

#[tokio::test]
async fn stop_during_backfill_preserves_cursor_and_resumes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    // Five index batches: the stop must land between the first and the last.
    const MANIFESTS: i64 = 2_560;
    let setup = setup("BLOB-STOP")?;
    schema(&setup.sandbox.data, false)?;
    legacy_manifests(&setup.sandbox.data, usize::try_from(MANIFESTS).unwrap())?;
    // Keep later batches running until the stop arrives, however fast the disk is.
    db(&setup.sandbox.data)?.execute_batch(
        "CREATE TRIGGER slow_batches BEFORE UPDATE OF cursor ON output_blob_backfill WHEN OLD.cursor<>'' BEGIN
           SELECT (WITH RECURSIVE burn(n) AS (
             VALUES(0) UNION ALL SELECT n+1 FROM burn WHERE n<2000000
           ) SELECT sum(n) FROM burn);
         END;",
    )?;
    let mut s = setup.start().await?;
    tokio::time::timeout(Duration::from_secs(10), async {
        while observe_scalar(
            &s.sandbox.data,
            "SELECT indexed>0 FROM output_blob_backfill WHERE id=1",
        )
        .await?
            != Some(1)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok::<_, HarnessError>(())
    })
    .await
    .map_err(|_| HarnessError("backfill never started".into()))??;
    let stop = Instant::now();
    s.agent.terminate().await?;
    let stop_elapsed = stop.elapsed();
    assert!(
        !s.agent.logs().contains("stop deadline reached"),
        "backfill required forced exit: {}",
        s.agent.logs()
    );
    butler_e2e::assert_wall_clock_budget!(
        stop_elapsed,
        Duration::from_secs(8),
        "normal stop deadline"
    );
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT complete FROM output_blob_backfill")?,
        0
    );
    let indexed = scalar(&s.sandbox.data, "SELECT indexed FROM output_blob_backfill")?;
    assert!(
        indexed > 0 && indexed < MANIFESTS,
        "worker did not stop between batches: {indexed}"
    );
    let cursor: String =
        db(&s.sandbox.data)?
            .query_row("SELECT cursor FROM output_blob_backfill", [], |r| r.get(0))?;
    db(&s.sandbox.data)?.execute_batch(&format!("DROP TRIGGER slow_batches; CREATE TRIGGER no_rewind BEFORE UPDATE OF cursor ON output_blob_backfill WHEN NEW.cursor<='{cursor}' BEGIN SELECT RAISE(ABORT,'cursor rewound'); END;"))?;
    s.gw = s.agent.start_again().await?;
    wait_for_completion(&s, Duration::from_secs(120)).await?;
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT indexed FROM output_blob_backfill")?,
        MANIFESTS
    );
    assert_eq!(
        scalar(&s.sandbox.data, "SELECT count(*) FROM output_blobs")?,
        MANIFESTS * 4
    );
    eprintln!(
        "BLOB-STOP indexed_at_stop={indexed} stop_ms={:.3}",
        stop_elapsed.as_secs_f64() * 1000.0
    );
    s.finish().await
}
