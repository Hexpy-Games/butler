//! The step's reply is committed, so the take is refused and the step's tools ran once.
use super::*;
use butler_platform::sqlite;
use rusqlite::OpenFlags;
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

struct TurnBarrier {
    armed: Arc<Mutex<Option<String>>>,
    events: mpsc::UnboundedReceiver<TcpStream>,
    server: tokio::task::JoinHandle<()>,
}

impl Drop for TurnBarrier {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl TurnBarrier {
    async fn start() -> Result<(Self, String), HarnessError> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?.to_string();
        let (send, events) = mpsc::unbounded_channel();
        let armed = Arc::new(Mutex::new(None));
        let target = armed.clone();
        let server = tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let send = send.clone();
                let target = target.clone();
                tokio::spawn(async move {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    reader.read_line(&mut line).await.unwrap();
                    if let Some(turn) = line
                        .strip_prefix("delivery_inserted\t")
                        .and_then(|line| line.strip_suffix('\n'))
                        && target.lock().unwrap().as_deref() == Some(turn)
                    {
                        send.send(reader.into_inner()).unwrap();
                    } else {
                        reader.into_inner().write_all(b"1").await.unwrap();
                    }
                });
            }
        });
        Ok((
            Self {
                armed,
                events,
                server,
            },
            address,
        ))
    }

    fn arm(&self, turn: String) {
        *self.armed.lock().unwrap() = Some(turn);
    }

    async fn held(&mut self) -> TcpStream {
        tokio::time::timeout(Duration::from_secs(30), self.events.recv())
            .await
            .unwrap()
            .unwrap()
    }
}

#[tokio::test]
async fn take_refused_once_reply_is_committed() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut barrier, address) = TurnBarrier::start().await?;
    let (s, script, server, first, chat) = crate::canon_link::setup_env(
        "CB-TAKE-COMMITTED",
        false,
        false,
        None,
        Some(("BUTLER_TEST_PAUSE_ADDR", address)),
    )
    .await?;
    let (plan, epics) = plan(&s, &script, &first).await?;
    data(
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"plan_run","plan_id":plan}),
        )
        .await?,
        200,
    );
    script.wait_held().await;
    let t = first_turn(&s, &chat).await?;
    barrier.arm(t.clone());
    script.release();
    let mut held = barrier.held().await;
    let db = sqlite::open_with_flags(
        s.sandbox.data.join("agent-runtime/btcc.sqlite"),
        OpenFlags::SQLITE_OPEN_READ_ONLY,
    )?;
    assert_eq!(
        db.query_row(
            "SELECT semantic_state FROM btcc_turns WHERE turn_id=?1",
            [&t],
            |r| r.get::<_, String>(0)
        )?,
        "delivery_committed"
    );

    let other = data(
        s.gw.post(
            "/sessions",
            json!({"title":"Another conversation","kind":"chat"}),
        )
        .await?,
        201,
    );
    let other = other["session"]["id"].as_str().unwrap();
    let cancellations = || {
        db.query_row("SELECT count(*) FROM canon_step_cancellations", [], |r| {
            r.get::<_, i64>(0)
        })
    };
    let mut released = false;
    let reply = {
        let route = format!("/sessions/{other}/canon/queue/take/{}", epics[0]);
        let request = s.gw.post(&route, json!({}));
        tokio::pin!(request);
        let mark = tokio::time::timeout(Duration::from_secs(30), async {
            while cancellations()? == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Ok::<_, rusqlite::Error>(())
        });
        tokio::select! {
            reply = &mut request => reply?,
            result = mark => {
                result.expect("take did not finish and made no cancellation mark")?;
                held.write_all(b"1").await?;
                released = true;
                request.await?
            }
        }
    };
    assert_eq!(reply.status, 409, "{}", reply.text);
    assert_eq!(cancellations()?, 0);
    let owner: String = db.query_row(
        "SELECT session_id FROM canon_session_queue WHERE epic_id=?1",
        [&epics[0]],
        |r| r.get(0),
    )?;
    assert_eq!(owner, butler_gateway::gateway::app_session_hint(&chat));
    if !released {
        held.write_all(b"1").await?;
    }
    wait_done(&s, &chat, 1).await?;
    assert_eq!(
        db.query_row::<i64, _, _>(
            "SELECT count(*) FROM btcc_guided_tool_calls WHERE turn_id=?1 AND tool_name='read_file'",
            [&t],
            |r| r.get(0),
        )?,
        1
    );
    assert_eq!(s.gw.turns(other).await?, [] as [serde_json::Value; 0]);
    drop(db);
    s.finish().await?;
    server.abort();
    Ok(())
}
