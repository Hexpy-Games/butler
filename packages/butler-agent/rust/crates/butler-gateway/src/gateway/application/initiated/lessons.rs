use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::super::{AppApplication, AppMemoryCommand, GatewayApplicationError, app_error};
use super::outbox;

impl AppApplication {
    /// Pulls pattern proposals and the weekly lessons digest into the outbox.
    pub(in crate::gateway::application) async fn collect_initiated(
        &self,
    ) -> Result<(), GatewayApplicationError> {
        let proposals = self.collect_proposals().await;
        let lessons = async {
            let view = self
                .dependencies
                .memory_management
                .execute(
                    AppMemoryCommand::LessonsDigest,
                    self.memory_event_sink(),
                    CancellationToken::new(),
                )
                .await?;
            let Some(week) = view["week"].as_str() else {
                return Ok(());
            };
            let items: Vec<_> = view["items"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .filter(|item| !item.trim().is_empty())
                .collect();
            if items.is_empty() {
                return Ok(());
            }
            let gate = self.initiated_gate().await?;
            let mut text = if gate.language == "ko" {
                String::from("최근 작업에서 배운 점이에요.")
            } else {
                String::from("Here's what I learned from recent work.")
            };
            for item in items {
                text.push_str("\n- ");
                text.push_str(item);
            }
            let source = format!("lessons:{week}");
            let clock = self.dependencies.identity_clock.clone();
            let inserted = self
                .storage
                .execute(move |db| {
                    outbox::enqueue(
                        db,
                        (&clock.new_uuid(), "general"),
                        &source,
                        "lessons_digest",
                        &text,
                        &json!({}),
                        &clock.now_iso(),
                    )
                })
                .await
                .map_err(app_error)?;
            if inserted {
                self.automation_wake.notify_one();
            }
            Ok(())
        }
        .await;
        if let Err(error) = lessons {
            let code = match &error {
                GatewayApplicationError::Public { code, .. } => code.as_str(),
                GatewayApplicationError::Internal { .. } => "internal_error",
            };
            butler_core::diagnostic!("{code}");
        }
        proposals
    }
}
