use butler_turn::conversation::OutsideTurn;

use crate::gateway::ApplicationFuture;

pub trait AppConversationImports: Send + Sync + 'static {
    fn write(&self, session_hint: String, batch: Vec<OutsideTurn>) -> ApplicationFuture<()>;
}
