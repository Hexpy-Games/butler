//! A queued completion of a deleted turn must not stop the memory queue.
use super::script::{remembering, say};
use super::support::*;
use super::{chat, conversation, delete};
use crate::memory_stubs::text_complete;
use crate::purged::purged;
use crate::rule_support as rules;
use butler_e2e::e2e::{HarnessError, scenario::Scenario};
use serde_json::{Value, json};
use std::{io::Write, path::Path};

/// The queue line of the completion observed in `conversation`, and its job.
fn notice(queue: &Path, conversation: &str) -> Result<(String, String), HarnessError> {
    for entry in std::fs::read_dir(queue.join("completion-observations"))? {
        let seen: Value = serde_json::from_slice(&std::fs::read(entry?.path())?)?;
        if seen["conversation_session_id"] != conversation {
            continue;
        }
        let line = json!({"schema_version":"butler.memory-sync-request.v3",
            "job_id":seen["job_id"],
            "source":{"kind":"conversation_turn","session_id":conversation,
                "turn_id":seen["conversation_turn_id"],
                "outcome_generation":seen["outcome_generation"]},
            "created_at":seen["completed_at"]});
        let job = seen["job_id"].as_str().unwrap().to_owned();
        return Ok((line.to_string(), job));
    }
    Err(HarnessError(format!(
        "no completion observed in {conversation}"
    )))
}

fn conversation_of(s: &Scenario, chat: &str) -> Result<String, HarnessError> {
    conversation(&chat_keys(s, chat)?, s)
}

#[tokio::test]
async fn purge_does_not_leave_a_notice_blocking_the_memory_queue() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = remembering("PURGE-QUEUED").await?;
    let (a, b) = (chat(&s, "A").await?, chat(&s, "B").await?);
    say(&s, &a, "The kettle is blue.").await?;
    say(&s, &b, "The lamp is green.").await?;
    text_complete(&s.sandbox.data, 2).await?;
    let of_a = conversation_of(&s, &a)?;
    let of_b = conversation_of(&s, &b)?;
    delete(&s, &a).await?;
    purged(&s, &a).await?;
    s.agent.terminate().await?;
    let queue = s.sandbox.data.join("cognition/memory/queue");
    let (first, first_job) = notice(&queue, &of_a)?;
    let (second, second_job) = notice(&queue, &of_b)?;
    let sync = queue.join("sync.jsonl");
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(&sync)?;
    writeln!(file, "{first}\n{second}")?;
    s.gw = s.agent.start_again().await?;
    rules::until(|| {
        std::fs::read_to_string(&sync)
            .is_ok_and(|text| !text.contains(&first_job) && !text.contains(&second_job))
    })
    .await;
    s.finish().await
}
