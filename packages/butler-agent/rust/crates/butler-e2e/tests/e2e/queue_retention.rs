//! Startup cleanup of settled inbound records.

use butler_e2e::e2e::{HarnessError, scenario::Setup};
use serde_json::json;
use std::{
    fs,
    time::{Duration, Instant, SystemTime},
};

#[tokio::test]
async fn settled_records_age_out_after_startup() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = Setup::new("QUEUE-RETENTION")?;
    let root = setup.sandbox.data.join("runtime/inbound-events");
    for state in ["processed", "failed", "processing"] {
        fs::create_dir_all(root.join(state))?;
    }
    let expired = [
        ("processed/old.json", "old"),
        ("failed/old-failed.json", "old-failed"),
        ("failed/old.json.recovered", "old"),
        ("failed/old.json.withdrawn", "old"),
    ];
    let held = [
        ("failed/held.json", "held"),
        ("processing/held.json", "held"),
        ("processed/pair.json", "pair"),
    ];
    let recent = [
        ("processed/recent.json", "recent"),
        ("failed/recent-failed.json", "recent-failed"),
        ("failed/pair.json", "pair"),
    ];
    let now = SystemTime::now();
    for (days, files) in [(31, expired.as_slice()), (31, &held), (29, &recent)] {
        for (name, id) in files {
            let path = root.join(name);
            fs::write(
                &path,
                serde_json::to_vec(&json!({"version":1,"queueId":id,
                    "envelope":{"eventId":id,"transport":"unsupported","accountId":"test",
                        "peer":{},"message":{"id":id,"text":"preserve me","timestamp":"2026-09-30T00:00:00Z"}},
                    "enqueuedAt":"2026-09-30T00:00:00Z","attempts":0,"metadata":{}}))?,
            )?;
            fs::File::options().write(true).open(&path)?.set_times(
                fs::FileTimes::new().set_modified(now - Duration::from_hours(24 * days)),
            )?;
        }
    }
    let s = setup.start().await?;
    let deadline = Instant::now() + Duration::from_secs(10);
    // Cleanup visits failed before processed, so removing processed/old.json exercises the failed/held.json guard.
    while expired.iter().any(|(name, _)| root.join(name).exists()) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    for (name, _) in expired {
        assert!(!root.join(name).exists(), "expired record remains: {name}");
    }
    for (name, _) in held.into_iter().chain(recent) {
        assert!(root.join(name).exists(), "retained record missing: {name}");
    }
    assert!(!root.join("pending/held.json").exists());
    s.finish().await
}
