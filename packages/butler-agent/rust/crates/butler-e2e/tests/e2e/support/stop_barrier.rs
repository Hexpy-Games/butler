//! The loopback side of the agent's named pause points.
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::mpsc,
};

/// Holds the agent at its points until the test writes to the held stream.
pub(crate) struct Barrier {
    events: mpsc::UnboundedReceiver<TcpStream>,
    server: tokio::task::JoinHandle<()>,
}
impl Drop for Barrier {
    fn drop(&mut self) {
        self.server.abort();
    }
}
impl Barrier {
    pub(crate) async fn start(point: &'static str) -> (Self, String) {
        Self::start_all(vec![point]).await
    }

    /// One barrier for several points; they are held in the order reached.
    pub(crate) async fn start_all(points: Vec<&'static str>) -> (Self, String) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (tx, events) = mpsc::unbounded_channel();
        let server = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let tx = tx.clone();
                let points = points.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).await.unwrap();
                    let reached = line.split('\t').next().unwrap_or_default();
                    if points.contains(&reached) {
                        tx.send(reader.into_inner()).unwrap();
                    } else {
                        reader.into_inner().write_all(b"1").await.unwrap();
                    }
                });
            }
        });
        (Self { events, server }, address)
    }

    /// No listed point is waiting to be released: none was reached since the
    /// last `held`.
    pub(crate) fn assert_none_held(&mut self) {
        assert!(self.events.try_recv().is_err(), "a held point was reached");
    }

    pub(crate) async fn held(&mut self) -> TcpStream {
        tokio::time::timeout(Duration::from_secs(30), self.events.recv())
            .await
            .unwrap()
            .unwrap()
    }
}
