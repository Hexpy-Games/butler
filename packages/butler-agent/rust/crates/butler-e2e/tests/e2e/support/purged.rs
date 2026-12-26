//! A permanent deletion answers at its commit; the purge worker finishes it.
#![allow(clippy::unwrap_used, reason = "E2E assertions")]
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use butler_platform::sqlite;
use std::time::{Duration, Instant};

/// Waits until the deletion receipt of `chat` is gone. The bound only detects a hang.
pub(crate) async fn purged(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let db = sqlite::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let left: i64 = db.query_row(
            "SELECT count(*) FROM app_session_delete_cleanups WHERE session_id=?1",
            [chat],
            |row| row.get(0),
        )?;
        if left == 0 {
            return Ok(());
        }
        assert!(
            Instant::now() < deadline,
            "deletion of {chat} was never purged:\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
