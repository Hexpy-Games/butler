//! A recall held past a stage's window keeps its text results.
use super::{ASK, assert_saved_instruction, batch, memory_stubs};
use butler_e2e::e2e::HarnessError;
use std::time::Duration;

/// Holds the recall at `point` for `hold` from the moment it gets there,
/// then expects the remembered text with complete graph coverage.
async fn recall_held(name: &str, point: &str, hold: Duration) -> Result<(), HarnessError> {
    let (setup, remember, code) = batch::setup(name)?;
    let release = setup.sandbox.root.join("lane-release");
    let s = setup
        .env("BUTLER_MEMORY_SYNC_TRACE", "1")
        .env("BUTLER_E2E_HOLD_POINT", point)
        .env("BUTLER_E2E_HOLD_RELEASE", release.to_string_lossy())
        .start()
        .await?;
    assert_eq!(s.turn("general", &remember).await?.1["state"], "delivered");
    memory_stubs::text_complete(&s.sandbox.data, 1).await?;
    let held = release.with_extension("held");
    let release_after_hold = async {
        tokio::time::timeout(Duration::from_secs(30), async {
            while !held.exists() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .expect("recall must reach its hold point");
        tokio::time::sleep(hold).await;
        std::fs::write(&release, b"")?;
        Ok::<_, HarnessError>(())
    };
    let (recalled, ()) = tokio::try_join!(batch::recall(&s, "general", ASK), release_after_hold)?;
    assert_eq!(
        recalled["output"]["coverage"]["graph"]["state"], "ok",
        "{recalled}"
    );
    assert_saved_instruction(&recalled, &code, 1);
    eprintln!("{name} held_ms>={} text_complete=true", hold.as_millis());
    s.finish().await
}

#[tokio::test]
async fn late_vector_lane_keeps_text_reserve() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    // The recall started before its lane held, so its whole deadline,
    // text reserve included, has passed when the lane returns.
    let total = Duration::from_millis(super::recall_budget::TOTAL_MS.try_into().unwrap());
    recall_held("MEM-LANE-OVERRUN", "memory_recall_vector_lane", total).await
}

#[tokio::test]
async fn stalled_candidate_read_keeps_text_results() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    // Longer than a candidate window that ends 1.5 s after the recall was
    // accepted, shorter than one that ends at the later stages' reserve.
    let hold = Duration::from_millis(1_600);
    recall_held("MEM-CANDIDATE-STALL", "memory_recall_candidates", hold).await
}
