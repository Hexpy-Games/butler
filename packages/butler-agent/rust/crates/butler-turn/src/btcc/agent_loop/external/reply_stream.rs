use std::sync::Arc;

use butler_core::tool_protocol::ToolName;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::btcc::AgentLoopProgress;

use super::super::{
    answer_join::join_cut,
    driver::keeps_reply_text,
    ports::ProviderStreamObserver,
    progress::{Status, model_waiting},
};

pub(super) struct ReplyStream {
    observer: Option<Arc<dyn ProviderStreamObserver>>,
    kept: String,
    kept_proposal: bool,
    reply: Reply,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "call, discard, proposal and thinking persistence are independent reply events"
)]
struct Reply {
    id: Option<String>,
    round_id: String,
    stream_id: String,
    sequence: u64,
    text: String,
    thinking: String,
    block: String,
    has_calls: bool,
    dropped: bool,
    marked: bool,
    thinking_saved: bool,
}

impl Reply {
    fn new(id: Option<&str>) -> Self {
        Self {
            id: id.map(str::to_owned),
            round_id: Uuid::new_v4().to_string(),
            stream_id: Uuid::new_v4().to_string(),
            sequence: 0,
            text: String::new(),
            thinking: String::new(),
            block: String::new(),
            has_calls: false,
            dropped: false,
            marked: false,
            thinking_saved: false,
        }
    }
}

impl ReplyStream {
    pub(super) fn new(observer: Option<Arc<dyn ProviderStreamObserver>>) -> Self {
        Self {
            observer,
            kept: String::new(),
            kept_proposal: false,
            reply: Reply::new(None),
        }
    }

    pub(super) fn text(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.reply.text.push_str(delta);
        self.reply.block.push_str(delta);
        self.reply.sequence = self.reply.sequence.saturating_add(1);
        if let Some(observer) = &self.observer {
            observer.event(&json!({
                "type": "text_delta", "target": "final_candidate",
                "streamId": self.reply.stream_id, "sequence": self.reply.sequence,
                "textDelta": delta,
            }));
        }
    }

    pub(super) fn thinking(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.reply.thinking.push_str(delta);
        self.reply.block.push_str(delta);
        if let Some(observer) = &self.observer {
            observer.event(&json!({
                "type": "reasoning_delta", "roundId": self.reply.round_id,
                "streamId": self.reply.stream_id, "textDelta": delta,
            }));
        }
    }

    pub(super) fn reset_block(&mut self) {
        self.reply.block.clear();
    }

    pub(super) fn whole_text(&mut self, text: &str) {
        if let Some(rest) = text.strip_prefix(self.reply.block.as_str()) {
            self.text(rest);
        }
        self.reset_block();
    }

    pub(super) fn whole_thinking(&mut self, text: &str) {
        if let Some(rest) = text.strip_prefix(self.reply.block.as_str()) {
            self.thinking(rest);
        }
        self.reset_block();
    }

    pub(super) fn call(&mut self, name: &str, input: Option<&Map<String, Value>>) {
        self.reply.marked |= name == ToolName::ProposePlan.as_str();
        self.reply.has_calls = true;
        let wait = input.and_then(|input| input.get("wait"));
        if !keeps_reply_text(name, wait, self.reply.marked) && !self.reply.dropped {
            self.reply.dropped = true;
            if let Some(observer) = &self.observer {
                observer.round_text_discarded();
            }
            if !self.kept_proposal {
                self.kept.clear();
            }
            if let Some(observer) = &self.observer {
                observer.round_text_continued(&self.kept);
            }
        }
    }

    pub(super) fn has_calls(&self) -> bool {
        self.reply.has_calls
    }

    pub(super) async fn next_reply(
        &mut self,
        id: Option<&str>,
        progress: &dyn AgentLoopProgress,
        model_ref: &str,
    ) {
        if id.is_some() && self.reply.id.as_deref() == id {
            return;
        }
        self.save_thinking(progress, model_ref).await;
        if self.reply.has_calls
            && (self.reply.marked || !self.reply.dropped)
            && !self.reply.text.trim().is_empty()
        {
            if self.reply.marked {
                if self.kept_proposal {
                    self.kept.clear();
                }
                self.kept_proposal = true;
            }
            self.kept = format!("{}\n\n", join_cut(&self.kept, &self.reply.text).trim_end());
            if let Some(observer) = &self.observer {
                observer.round_text_continued(&self.kept);
            }
        } else if !self.reply.has_calls
            && !self.reply.text.is_empty()
            && let Some(observer) = &self.observer
        {
            observer.round_text_discarded();
        }
        self.reply = Reply::new(id);
    }

    pub(super) fn last_text(&self) -> &str {
        if self.reply.dropped {
            ""
        } else {
            &self.reply.text
        }
    }

    pub(super) fn answer(&self, last: &str) -> String {
        if self.kept.is_empty() {
            last.to_owned()
        } else {
            join_cut(&self.kept, last).trim_end().to_owned()
        }
    }

    pub(super) fn discard(&mut self) {
        if let Some(observer) = &self.observer {
            observer.round_text_discarded();
            observer.round_text_continued("");
        }
        self.kept.clear();
        self.kept_proposal = false;
        self.reply = Reply::new(None);
    }

    pub(super) fn reject(&mut self) {
        if let Some(observer) = &self.observer {
            observer.round_text_rejected();
        }
        self.kept.clear();
        self.kept_proposal = false;
        self.reply = Reply::new(None);
    }

    pub(super) fn delivered(&self) {
        if let Some(observer) = &self.observer {
            observer.round_text_continued("");
        }
    }

    pub(super) async fn save_thinking(
        &mut self,
        progress: &dyn AgentLoopProgress,
        model_ref: &str,
    ) {
        if self.reply.thinking_saved
            || self.reply.thinking.trim().is_empty()
            || !progress.thinking_capture()
        {
            return;
        }
        self.reply.thinking_saved = true;
        let _ = model_waiting(
            progress,
            &self.reply.round_id,
            Status::Completed,
            Some(model_ref),
            Some(&self.reply.thinking),
        )
        .await;
    }
}
