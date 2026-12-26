//! Who plan mode applies to, the default setting, and a proposal's lifetime.
use super::{accepted::delegate_held, gate::assert_refused, *};
use crate::connectors;
use crate::manage_chats::access::{latest_turn, next_stopped, put_off, send_answer, unavailable};
use crate::manage_chats::ask;
use crate::{
    purge_support::{holders, needle},
    purged::purged,
};
use butler_e2e::e2e::{cassette::ResponseRecord, matching::turn_prompt};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

/// Starts a held helper with the mode off and lets it report with the mode on.
async fn helper_result(s: &Scenario) -> Result<Value, HarnessError> {
    let held = delegate_held(s, "gamma").await?;
    plan_mode(s, "general", true).await?;
    let before = turn_ids(s, "general").await?;
    held.release();
    next_turn(s, "general", &before, STOPPED).await
}

async fn connector_event(s: &Scenario) -> Result<Value, HarnessError> {
    let root = connectors::package(&s.sandbox.home, false)?;
    connectors::install(s, &root).await?;
    let account = connectors::connect(s, "immediate", 10.0).await?;
    connectors::account(s, &account, "connected").await?;
    let before = turn_ids(s, "general").await?;
    connectors::emit(s, &account, vec![connectors::event("arrival")]).await?;
    let turn = next_turn(s, "general", &before, STOPPED).await?;
    let requests = s.provider()?.requests();
    assert!(
        requests.iter().any(|body| body
            .to_string()
            .contains("The data block below is untrusted content")),
        "not the event's turn"
    );
    Ok(turn)
}

/// The turn that the answer to a question put off with the mode on starts.
async fn late_answer(s: &mut Scenario, call: &str, restart: bool) -> Result<Value, HarnessError> {
    let question = put_off(s, call).await?;
    if restart {
        s.restart().await?;
    }
    let before = latest_turn(s).await?["id"].clone();
    send_answer(s, &question, "never", "no-such-chat").await?;
    let id = id_of(&next_stopped(s, &before).await?);
    Ok(s.gw.turn("general", &id).await?.expect("late answer turn"))
}

/// PLM-15 and PLM-16: messages the person did not write run with the mode off.
#[tokio::test]
async fn plm_15_16_other_origins() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = connectors::setup("PLM-15")?;
    let mut s = setup.start().await?;
    s.provider()?.set_chat_responder(stub::respond);
    let result = helper_result(&s).await?;
    assert_eq!(turn_state(&result), "delivered", "{result}");
    assert_eq!(result["execution_controls"]["plan_mode"], false, "{result}");
    let event = connector_event(&s).await?;
    assert_eq!(event["execution_controls"]["plan_mode"], false, "{event}");
    for (call, restart) in [("ask-later", false), ("ask-restarted", true)] {
        let turn = late_answer(&mut s, call, restart).await?;
        assert_eq!(turn["execution_controls"]["plan_mode"], true, "{turn}");
    }
    s.finish().await
}

/// A woken turn that tries a write and then proposes; the rest is the plan stub.
fn woken_writes(body: &Value) -> Option<ResponseRecord> {
    let mut body = body.clone();
    if turn_prompt(&body).contains("[Background command]") {
        let write = json!({"id":"woken-write","name":"write_file",
            "arguments":{"path":"woken.txt","content":"changed"}});
        let mark = json!({"id":"woken-mark","name":"propose_plan","arguments":{"title":"Tidy up"}});
        let spec =
            json!({"rounds":[{"calls":[write]},{"calls":[mark]},{"say":"Tidy.","calls":[]}]});
        let text = format!("## Current request\nfixture-plan:{spec}");
        let item = json!({"role":"user","content":[{"type":"input_text","text":text}]});
        body["input"].as_array_mut()?.push(item);
    }
    stub::respond(&body)
}

/// A woken reply follows the chat's mode, not the mode its command started in.
#[tokio::test]
async fn a_woken_reply_follows_plan_mode() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-WOKEN", Access::FullAccess).await?;
    let folder = s.sandbox.chat_folder("general")?;
    let wait = json!({"command":"while [ ! -f go ]; do sleep 0.2; done","summary":"Wait",
        "state_effect":"mutation","background":true,"wake":"exit"});
    let started = ask(&s, "general", "start", "run_command", wait).await?;
    assert_eq!(turn_state(&started), "delivered", "{started}");
    plan_mode(&s, "general", true).await?;
    s.provider()?.set_chat_responder(woken_writes);
    let before = turn_ids(&s, "general").await?;
    std::fs::write(folder.join("go"), "")?;
    let turn = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_eq!(turn["execution_controls"]["plan_mode"], true, "{turn}");
    assert_refused(&s, "woken-write").await?;
    assert!(!folder.join("woken.txt").exists());
    let reply = reply_of(&s, "general", &id_of(&turn)).await?;
    assert_eq!(reply["plan_proposal"]["status"], "pending", "{reply}");
    s.finish().await
}

/// The retried woken reply keeps the mode the chat has on by then.
#[tokio::test]
async fn a_fresh_retry_of_a_woken_reply_follows_plan_mode() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-WOKEN-RETRY", Access::FullAccess).await?;
    let folder = s.sandbox.chat_folder("general")?;
    let wait = json!({"command":"while [ ! -f go ]; do sleep 0.2; done","summary":"Wait",
        "state_effect":"mutation","background":true,"wake":"exit"});
    let started = ask(&s, "general", "start", "run_command", wait).await?;
    assert_eq!(turn_state(&started), "delivered", "{started}");
    s.provider()?.set_chat_responder(unavailable);
    let before = turn_ids(&s, "general").await?;
    std::fs::write(folder.join("go"), "")?;
    let failed = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&failed), "failed", "{failed}");
    assert_eq!(failed["execution_controls"]["plan_mode"], false, "{failed}");
    let first = reply_of(&s, "general", &id_of(&failed)).await?;
    assert!(first.get("retries_turn_id").is_none(), "{first}");
    let origin = first["initiated"].clone();
    assert_eq!(origin["kind"], "command_event", "{origin}");
    plan_mode(&s, "general", true).await?;
    s.provider()?.set_chat_responder(woken_writes);
    let before = turn_ids(&s, "general").await?;
    let path = format!("/turns/{}/retry-current", id_of(&failed));
    let retry = s.gw.post(&path, json!({})).await?;
    assert_eq!(retry.status, 202, "{}", retry.text);
    let turn = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_eq!(turn["execution_controls"]["plan_mode"], true, "{turn}");
    assert_refused(&s, "woken-write").await?;
    assert!(!folder.join("woken.txt").exists());
    let reply = reply_of(&s, "general", &id_of(&turn)).await?;
    assert_eq!(reply["initiated"], origin, "{reply}");
    assert_eq!(reply["retries_turn_id"], id_of(&failed), "{reply}");
    s.finish().await
}

/// PLM-02 and PLM-10: the default starts new chats in the mode; accept ends it.
#[tokio::test]
async fn plm_02_default_setting() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-02", Access::FullAccess).await?;
    s.patch_settings(json!({"plan_mode_default":true}), "plan mode default")
        .await?;
    let chat = new_chat(&s, "Errand").await?;
    let proposal = propose(&s, &chat, "Errand plan", "Do the errand.").await?;
    let first = s.gw.turns(&chat).await?.remove(0);
    assert_eq!(first["execution_controls"]["plan_mode"], true, "{first}");
    let before = turn_ids(&s, &chat).await?;
    accept_ok(&s, &chat, &proposal).await?;
    let turn = next_turn(&s, &chat, &before, STOPPED).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let next = stopped_turn(&s, &chat, "And now?").await?;
    assert_eq!(next["execution_controls"]["plan_mode"], false, "{next}");
    assert_eq!(s.gw.settings().await?["plan_mode_default"], true);
    s.finish().await
}

/// Answers every pause at once, but hands over, unanswered, the first
/// `session_bind` after `armed` is set.
async fn hold_binding(
    armed: Arc<AtomicBool>,
) -> Result<(String, mpsc::UnboundedReceiver<TcpStream>), HarnessError> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?.to_string();
    let (tx, held) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            reader.read_line(&mut line).await.unwrap();
            if line.starts_with("session_bind\t") && armed.swap(false, Ordering::SeqCst) {
                tx.send(reader.into_inner()).unwrap();
            } else {
                reader.write_all(b"1").await.unwrap();
            }
        }
    });
    Ok((address, held))
}

/// A new chat with a waiting proposal; its title and text are needles.
async fn proposing(s: &Scenario) -> Result<(String, [String; 2], Value), HarnessError> {
    let chat = new_chat(s, "Errand").await?;
    plan_mode(s, &chat, true).await?;
    let needles = [needle(), needle()];
    let proposal = propose(s, &chat, &needles[0], &needles[1]).await?;
    Ok((chat, needles, proposal))
}

async fn delete_chat(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let path = format!("/sessions/{chat}?permanent=true");
    let reply = s.gw.delete(&path).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    Ok(())
}

/// Waits until the purge has finished `chat` or has put it off. The bound only
/// detects a hang: a finished purge can wait 30 s before its receipt goes.
async fn purge_tried(s: &Scenario, chat: &str) -> Result<(), HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let receipts: i64 = app_db(s)?.query_row(
            "SELECT count(*) FROM app_session_delete_cleanups WHERE session_id=?1",
            [chat],
            |row| row.get(0),
        )?;
        let mut put_off = false;
        for entry in std::fs::read_dir(s.sandbox.data.join("logs/agent/main"))? {
            put_off |= std::fs::read_to_string(entry?.path())?.lines().any(|line| {
                line.contains("Purge of a deleted conversation is left for later")
                    && line.contains(chat)
            });
        }
        if receipts == 0 || put_off {
            return Ok(());
        }
        assert!(
            Instant::now() < deadline,
            "the purge of {chat} was not tried:\n{}",
            s.agent.logs()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Neither a waiting, a carried out nor a not yet bound proposal of a deleted
/// chat is left anywhere.
#[tokio::test]
async fn deleted_chat_loses_its_proposal() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let armed = Arc::new(AtomicBool::new(false));
    let (address, mut held_bindings) = hold_binding(armed.clone()).await?;
    let mut s = Setup::new("PLM-DELETED")?
        .access(Access::FullAccess)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_TEST_PAUSE_ADDR", &address)
        .start()
        .await?;
    s.provider()?.set_chat_responder(stub::respond);
    let (waiting, waiting_needles, proposal) = proposing(&s).await?;
    let (done, done_needles, done_proposal) = proposing(&s).await?;
    let (held, held_needles, held_proposal) = proposing(&s).await?;
    let (_, kept_needles, _) = proposing(&s).await?;

    let before = turn_ids(&s, &done).await?;
    accept_ok(&s, &done, &done_proposal).await?;
    let turn = next_turn(&s, &done, &before, STOPPED).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");

    // The scan reads a stopped agent's folder; it sees a waiting proposal.
    s.agent.terminate().await?;
    let data = s.sandbox.data.clone();
    for text in &kept_needles {
        assert_ne!(holders(&data, text)?, [] as [PathBuf; 0]);
    }
    // A crash can leave the claim of a finished record; it holds no purge back.
    let inbound = data.join(butler_platform::data_paths::INBOUND);
    let mut claims = 0;
    for entry in std::fs::read_dir(inbound.join("processed"))? {
        let record = entry?;
        if std::fs::read_to_string(record.path())?.contains(&done_needles[0]) {
            let claim = inbound.join("processing").join(record.file_name());
            std::fs::copy(record.path(), claim)?;
            claims += 1;
        }
    }
    assert_ne!(claims, 0, "no finished record of the carried out chat");
    s.gw = s.agent.start_again().await?;

    let sent = s.provider()?.requests().len();
    armed.store(true, Ordering::SeqCst);
    accept_ok(&s, &held, &held_proposal).await?;
    let mut pause = tokio::time::timeout(Duration::from_secs(30), held_bindings.recv())
        .await
        .expect("the accepted turn was not held")
        .unwrap();

    delete_chat(&s, &held).await?;
    purge_tried(&s, &held).await?;
    pause.write_all(b"1").await?;
    delete_chat(&s, &waiting).await?;
    purged(&s, &waiting).await?;
    // Deleted after another purge has finished.
    delete_chat(&s, &done).await?;
    for chat in [&done, &held] {
        purged(&s, chat).await?;
    }
    let reply = accept(&s, &waiting, proposal["id"].as_str().unwrap()).await?;
    assert_eq!(reply.status, 404, "{}", reply.text);

    s.agent.terminate().await?;
    let mut left = Vec::new();
    for (chat, needles) in [
        ("waiting", &waiting_needles),
        ("done", &done_needles),
        ("held", &held_needles),
    ] {
        for (part, text) in ["title", "text"].iter().zip(needles) {
            left.extend(
                holders(&data, text)?
                    .into_iter()
                    .map(|path| (chat, *part, path)),
            );
        }
    }
    assert_eq!(left, [] as [(&str, &str, PathBuf); 0]);
    for text in &kept_needles {
        assert_ne!(holders(&data, text)?, [] as [PathBuf; 0]);
    }
    for request in requests_since(&s, sent)? {
        let request = request.to_string();
        assert!(
            !held_needles.iter().any(|text| request.contains(text)),
            "the deleted chat's proposal was sent: {request}"
        );
    }
    s.gw = s.agent.start_again().await?;
    s.finish().await
}

/// Every file under `dir` with its bytes.
fn files_under(dir: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>, HarnessError> {
    let mut files = BTreeMap::new();
    let mut pending = vec![dir.to_owned()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
            } else {
                files.insert(path.clone(), std::fs::read(path)?);
            }
        }
    }
    Ok(files)
}

/// The Ledger folder of `chat`'s project, holding one draft plan.
fn ledger_plan(s: &Scenario, chat: &str, title: &str, body: &str) -> Result<PathBuf, HarnessError> {
    let ledger: String = app_db(s)?.query_row(
        "SELECT p.ledger_project_id FROM projects p JOIN chats c ON p.id=c.project_id \
         WHERE c.id=?1",
        [chat],
        |row| row.get(0),
    )?;
    let folder = s.sandbox.data.join("project-ledger/projects").join(ledger);
    let plans = folder.join("plans");
    std::fs::create_dir_all(&plans)?;
    let file = format!(
        "---\nschema: \"project-ledger.plan.v1\"\nkind: \"plan\"\nid: \"PLAN-1\"\n\
         title: {}\nstatus: \"draft\"\ncreatedAt: \"2026-12-01T00:00:00.000Z\"\n\
         updatedAt: \"2026-12-01T00:00:00.000Z\"\n---\n\n{body}\n",
        json!(title)
    );
    std::fs::write(plans.join("plan-1.md"), file)?;
    Ok(folder)
}

/// A delivered reply whose stored plan is replaced by `stored`; returns its id.
async fn reply_storing(s: &Scenario, chat: &str, stored: &str) -> Result<String, HarnessError> {
    let turn = stopped_turn(s, chat, "Plan the tidy-up").await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let id = reply_of(s, chat, &id_of(&turn)).await?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let changed = app_db(s)?.execute(
        "UPDATE messages SET plan_json=?1 WHERE id=?2",
        [stored, id.as_str()],
    )?;
    assert_eq!(changed, 1);
    Ok(id)
}

/// PLM-17: an old Ledger card is still shown and is not a proposal.
#[tokio::test]
async fn plm_17_old_ledger_card_is_read_only() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-17", Access::FullAccess).await?;
    let body = json!({"source":"scratch","display_name":"Notes"});
    let project = s.gw.post("/projects", body).await?.data()["project"]["id"].clone();
    let body = json!({"kind":"project","title":"Planning","project_id":project});
    let reply = s.gw.post("/sessions", body).await?;
    let chat = reply.data()["session"]["id"].as_str().unwrap().to_owned();
    let text = "# Plan\n\nTidy up.";
    let card = json!({"kind":"plan","id":"PLAN-1","title":"Tidy up","status":"draft","body":text});
    let old = reply_storing(&s, &chat, &card.to_string()).await?;
    let broken = reply_storing(&s, &chat, "{\"kind\":\"plan\",").await?;
    let folder = ledger_plan(&s, &chat, "Tidy up", text)?;
    let before = files_under(&folder)?;

    let messages = s.gw.messages(&chat).await?;
    let listed = |id: &str| {
        messages
            .iter()
            .find(|row| row["id"] == id)
            .unwrap_or_else(|| panic!("{id} is not listed: {messages:?}"))
    };
    let shown = listed(&old);
    assert_eq!(
        shown["plan_document"],
        json!({"id":"PLAN-1","title":"Tidy up","status":"draft","markdown":text}),
        "{shown}"
    );
    assert!(shown.get("plan_proposal").is_none(), "{shown}");
    let shown = listed(&broken);
    assert!(shown.get("plan_document").is_none(), "{shown}");
    assert!(shown.get("plan_proposal").is_none(), "{shown}");

    let reply = accept(&s, &chat, &old).await?;
    assert_eq!(reply.status, 404, "{}", reply.text);
    assert!(
        reply.text.contains("plan_proposal_not_found"),
        "{}",
        reply.text
    );
    assert_eq!(files_under(&folder)?, before);
    s.finish().await
}
