//! Weak callbacks for durable runtime changes observed by the App projection.
use std::sync::Arc;

use super::super::AppApplication;

impl AppApplication {
    pub fn transcript_append_listener(&self) -> crate::gateway::TranscriptAppendListener {
        self.projection.append_listener()
    }

    pub fn inbound_settlement_listener(&self) -> crate::gateway::InboundSettlementListener {
        self.projection.settlement_listener()
    }

    pub fn stop_settlement_listener(&self) -> crate::gateway::InboundSettlementListener {
        let wake = self.stop_wake.clone();
        Arc::new(move || wake.notify_one())
    }
}
