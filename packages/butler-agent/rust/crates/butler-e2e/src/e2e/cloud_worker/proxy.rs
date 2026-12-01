//! A per-device HTTP proxy that can drop calls and WebSocket connections.
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::{JoinHandle, JoinSet};

use super::{HarnessError, harness_error};

const MAX_HEAD: u64 = 64 * 1024;

#[derive(Default)]
struct Traffic {
    cut: AtomicBool,
    calls: AtomicUsize,
    refused: AtomicUsize,
    attempts: AtomicUsize,
    sockets: AtomicUsize,
}

pub struct Proxy {
    address: SocketAddr,
    traffic: Arc<Traffic>,
    generation: watch::Sender<u64>,
    listener: JoinHandle<()>,
}

impl Proxy {
    pub async fn start(upstream: &str) -> Result<Self, HarnessError> {
        let upstream = upstream
            .strip_prefix("http://")
            .and_then(|address| address.parse::<SocketAddr>().ok())
            .ok_or_else(|| harness_error(format!("invalid Worker URL: {upstream}")))?;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let traffic = Arc::new(Traffic::default());
        let (generation, _) = watch::channel(0);
        let task = tokio::spawn(listen(
            listener,
            upstream,
            traffic.clone(),
            generation.clone(),
        ));
        Ok(Self {
            address,
            traffic,
            generation,
            listener: task,
        })
    }

    pub fn url(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn cut(&self, cut: bool) {
        self.traffic.cut.store(cut, Ordering::SeqCst);
        if cut {
            self.generation
                .send_modify(|generation| *generation = generation.wrapping_add(1));
        }
    }

    pub fn calls(&self) -> usize {
        self.traffic.calls.load(Ordering::SeqCst)
    }

    pub fn refused(&self) -> usize {
        self.traffic.refused.load(Ordering::SeqCst)
    }

    pub fn attempts(&self) -> usize {
        self.traffic.attempts.load(Ordering::SeqCst)
    }

    pub fn sockets(&self) -> usize {
        self.traffic.sockets.load(Ordering::SeqCst)
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

async fn listen(
    listener: TcpListener,
    upstream: SocketAddr,
    traffic: Arc<Traffic>,
    generation: watch::Sender<u64>,
) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => {
                let Ok((client, _)) = accepted else { return };
                let traffic = traffic.clone();
                let mut cut = generation.subscribe();
                connections.spawn(async move {
                    tokio::select! {
                        _ = cut.changed() => {}
                        _ = proxy(client, upstream, &traffic) => {}
                    }
                });
            }
            result = connections.join_next(), if !connections.is_empty() => {
                if let Some(Err(error)) = result
                    && let Ok(panic) = error.try_into_panic()
                {
                    std::panic::resume_unwind(panic);
                }
            }
        }
    }
}

async fn proxy(client: TcpStream, upstream: SocketAddr, traffic: &Traffic) -> io::Result<()> {
    let (client_read, mut client_write) = client.into_split();
    let mut client_read = BufReader::new(client_read);
    let mut head = Vec::new();
    read_head(&mut client_read, &mut head).await?;
    let Some(upgrade) = observe(&head, traffic)? else {
        return Ok(());
    };
    let (mut server_read, mut server_write) = TcpStream::connect(upstream).await?.into_split();
    server_write.write_all(&head).await?;
    if upgrade {
        let mut server_read = BufReader::new(server_read);
        read_head(&mut server_read, &mut head).await?;
        let status = std::str::from_utf8(&head).map_err(io::Error::other)?;
        let upgraded = status.split_whitespace().nth(1) == Some("101");
        client_write.write_all(&head).await?;
        client_write.write_all(server_read.buffer()).await?;
        let buffered = server_read.buffer().len();
        server_read.consume(buffered);
        let _socket = upgraded.then(|| SocketCount::open(&traffic.sockets));
        server_write.write_all(client_read.buffer()).await?;
        let buffered = client_read.buffer().len();
        client_read.consume(buffered);
        tokio::select! {
            result = tokio::io::copy(&mut server_read, &mut client_write) => result.map(|_| ()),
            result = tokio::io::copy(&mut client_read, &mut server_write) => result.map(|_| ()),
        }
    } else {
        let mut responses = JoinSet::new();
        responses.spawn(async move { tokio::io::copy(&mut server_read, &mut client_write).await });
        tokio::select! {
            _ = responses.join_next() => Ok(()),
            result = forward_requests(&mut client_read, &mut server_write, &mut head, traffic) => result,
        }
    }
}

async fn read_head(reader: &mut (impl AsyncBufRead + Unpin), head: &mut Vec<u8>) -> io::Result<()> {
    head.clear();
    let mut limited = reader.take(MAX_HEAD);
    while limited.read_until(b'\n', head).await? != 0 {
        if head.ends_with(b"\r\n\r\n") {
            return Ok(());
        }
    }
    Err(io::Error::other("incomplete HTTP head within 64 KiB"))
}

/// Returns None while cut, otherwise whether the request is a WebSocket upgrade.
fn observe(head: &[u8], traffic: &Traffic) -> io::Result<Option<bool>> {
    let head = std::str::from_utf8(head).map_err(io::Error::other)?;
    let mut lines = head.lines();
    let mut request = lines.next().unwrap_or_default().split_whitespace();
    let method = request.next().unwrap_or_default();
    let path = request.next().unwrap_or_default();
    let members = method == "GET" && path.ends_with("/members");
    let upgrade = lines
        .filter_map(|line| line.split_once(':'))
        .any(|(key, value)| {
            key.eq_ignore_ascii_case("upgrade") && value.trim().eq_ignore_ascii_case("websocket")
        });
    if method == "POST" && path.ends_with("/call") {
        traffic.calls.fetch_add(1, Ordering::SeqCst);
    }
    if members || upgrade {
        traffic.attempts.fetch_add(1, Ordering::SeqCst);
    }
    if traffic.cut.load(Ordering::SeqCst) {
        if members {
            traffic.refused.fetch_add(1, Ordering::SeqCst);
        }
        return Ok(None);
    }
    Ok(Some(upgrade))
}

async fn forward_requests(
    client: &mut (impl AsyncBufRead + Unpin),
    server: &mut (impl AsyncWrite + Unpin),
    head: &mut Vec<u8>,
    traffic: &Traffic,
) -> io::Result<()> {
    loop {
        let mut length = 0;
        let text = std::str::from_utf8(head).map_err(io::Error::other)?;
        for (key, value) in text.lines().skip(1).filter_map(|line| line.split_once(':')) {
            assert!(
                !key.eq_ignore_ascii_case("transfer-encoding"),
                "proxy requires Content-Length framing"
            );
            if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().map_err(io::Error::other)?;
            }
        }
        if tokio::io::copy(&mut (&mut *client).take(length), server).await? != length {
            return Err(io::Error::other("incomplete HTTP request body"));
        }
        read_head(client, head).await?;
        let Some(upgrade) = observe(head, traffic)? else {
            return Ok(());
        };
        assert!(!upgrade, "WebSocket upgrade must be the first request");
        server.write_all(head).await?;
    }
}

struct SocketCount<'a>(&'a AtomicUsize);

impl<'a> SocketCount<'a> {
    fn open(count: &'a AtomicUsize) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count)
    }
}

impl Drop for SocketCount<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
