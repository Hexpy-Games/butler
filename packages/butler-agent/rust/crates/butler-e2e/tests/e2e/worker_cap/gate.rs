//! Holds a stubbed turn until the test lets it go on.
use tokio::sync::watch;

pub(crate) struct Gate(watch::Sender<bool>);
impl Gate {
    pub(super) fn new() -> Self {
        Self(watch::channel(false).0)
    }
    pub(crate) fn add_permits(&self, _: usize) {
        self.0.send_replace(true);
    }
    pub(crate) async fn wait(&self) {
        let mut state = self.0.subscribe();
        while !*state.borrow_and_update() {
            state.changed().await.unwrap();
        }
    }
}
