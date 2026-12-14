//! Canon steps the repair leaves as they are, because Canon keeps them.
use std::collections::HashSet;

use serde_json::{Value, json};

use super::{Candidates, QueueClaim};
use crate::gateway::application::AppApplication;
use crate::gateway::{AppCanonOperation, GatewayApplicationError};

/// The Canon step a queue row posts: (step op, epic, owner session).
pub(super) type CanonStep = (String, String, String);
/// Links a queue row `q` to the Canon step message it posts.
pub(super) const STEP_JOIN: &str = "LEFT JOIN app_initiated_messages i ON i.chat_id=q.chat_id \
    AND i.message_id=q.client_message_id AND i.kind='canon_step'";
pub(super) const STEP_COLUMNS: &str = "i.source_key,json_extract(i.payload_json,'$.epic_id'),json_extract(i.payload_json,'$.session_id')";

impl AppApplication {
    /// Step turns, queue rows and posts Canon keeps, which the repair leaves
    /// as they are: a step Canon holds (`hold_reason` set) for the owner's
    /// delete-or-run choice, and a step with an unresolved withdrawal mark.
    /// Its receipt would clear the mark and start the epic's next waiting step
    /// (`engine::turn_ended`), so it stays with Canon's own cancellation.
    /// Every other step the repair closes ends on Canon's fail: held, never advanced.
    pub(super) async fn held_steps(
        &self,
        read: &Candidates,
    ) -> Result<HashSet<String>, GatewayApplicationError> {
        let open = |chat: &String| !read.archived.contains(chat);
        let mut steps: Vec<(String, CanonStep)> = Vec::new();
        for turn in read.turns.iter().filter(|turn| open(&turn.chat)) {
            steps.extend(turn.step.clone().map(|step| (turn.id.clone(), step)));
            if let Some(QueueClaim {
                id,
                step: Some(step),
                ..
            }) = &turn.queue
            {
                steps.push((id.clone(), step.clone()));
            }
        }
        for (_, rows) in read.queued.iter().filter(|(chat, _)| open(chat)) {
            steps.extend(
                rows.iter()
                    .filter_map(|row| Some((row.id.clone(), row.step.clone()?))),
            );
        }
        for (_, posts) in read.posts.iter().filter(|(chat, _)| open(chat)) {
            steps.extend(
                posts
                    .iter()
                    .filter_map(|(id, _, step)| Some((id.clone(), step.clone()?))),
            );
        }
        if steps.is_empty() {
            return Ok(HashSet::new());
        }
        let marked: HashSet<String> = self
            .canon_queue("cancellations", String::new(), json!({}))
            .await?
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["op_id"].as_str().map(str::to_owned))
            .collect();
        let mut held = HashSet::new();
        for (id, (op, epic, session)) in steps {
            let current = self
                .canon_queue("owner", session, json!({"epic_id": epic}))
                .await?;
            let holds = current["step_op_id"] == op.as_str() && !current["hold_reason"].is_null();
            if holds || marked.contains(&op) {
                held.insert(id);
            }
        }
        Ok(held)
    }

    async fn canon_queue(
        &self,
        action: &str,
        session_id: String,
        input: Value,
    ) -> Result<Value, GatewayApplicationError> {
        self.dependencies
            .canon
            .canon_operation(AppCanonOperation::Queue {
                session_id,
                action: action.into(),
                input,
            })
            .await
    }
}

pub(super) fn canon_step(
    row: &rusqlite::Row<'_>,
    first: usize,
) -> rusqlite::Result<Option<CanonStep>> {
    Ok(
        match (row.get(first)?, row.get(first + 1)?, row.get(first + 2)?) {
            (Some(op), Some(epic), Some(session)) => Some((op, epic, session)),
            _ => None,
        },
    )
}
