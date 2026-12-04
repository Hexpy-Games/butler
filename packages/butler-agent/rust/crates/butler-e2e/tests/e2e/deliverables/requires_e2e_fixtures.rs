use super::*;
use butler_platform::sqlite::{self, Connection};
use rusqlite::OpenFlags;
use std::time::{Duration, Instant};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpStream,
    sync::mpsc,
};

mod committed_reply;
mod late_final;

struct DeliveryBarrier {
    events: mpsc::UnboundedReceiver<TcpStream>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for DeliveryBarrier {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl DeliveryBarrier {
    async fn start() -> Result<(Self, String), HarnessError> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?.to_string();
        let (send, events) = mpsc::unbounded_channel();
        let server = tokio::spawn(async move {
            let held = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let send = send.clone();
                let held = held.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).await.unwrap();
                    if line.starts_with("delivery_inserted\t")
                        && !held.swap(true, std::sync::atomic::Ordering::Relaxed)
                    {
                        send.send(reader.into_inner()).unwrap();
                    } else {
                        reader.into_inner().write_all(b"1").await.unwrap();
                    }
                });
            }
        });
        Ok((Self { events, server }, address))
    }

    async fn held(&mut self) -> TcpStream {
        tokio::time::timeout(Duration::from_secs(30), self.events.recv())
            .await
            .unwrap()
            .unwrap()
    }
}

async fn poll<T>(timeout: Duration, mut ready: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = ready() {
            return Some(value);
        }
        if Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn app_db(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(sqlite::open_with_flags(
        s.sandbox.data.join("app-server/butler-client.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}

fn engine_db(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(sqlite::open_with_flags(
        s.sandbox.data.join("agent-runtime/btcc.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?)
}
