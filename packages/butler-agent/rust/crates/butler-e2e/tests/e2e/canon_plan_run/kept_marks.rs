//! Work that opened outside text keeps its mark wherever its text shows: the run note, a queue result, the record left after a deletion.
use super::run_note::{NOTE, arrive, requests, run_plan, step_request};
use super::unfinished::wait_card;
use super::*;
use crate::butler_step::step;
use crate::canon_link::stub::Script;
use butler_e2e::e2e::scenario::Scenario;
use serde_json::Value;
use std::sync::atomic::Ordering;

/// The last tool result of a turn Butler started that makes `call`.
async fn result(
    s: &Scenario,
    script: &Script,
    chat: &str,
    text: &str,
    call: (&'static str, Value),
) -> Result<Value, HarnessError> {
    script.calls.lock().unwrap().insert(text.into(), vec![call]);
    let from = script.requests.lock().unwrap().len();
    step(s, chat, text, false).await?;
    let requests = script.requests.lock().unwrap();
    let output = requests[from..]
        .iter()
        .flat_map(|body| body["input"].as_array().into_iter().flatten())
        .rfind(|item| item["type"] == "function_call_output")
        .expect("a tool result")["output"]
        .as_str()
        .expect("text");
    Ok(serde_json::from_str(output)?)
}

/// The step stayed open; the user's reply opened the text and closed the Work.
#[tokio::test]
async fn a_result_the_user_closed_after_opening_outside_text_stays_out_of_the_note()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) =
        crate::canon_link::setup("CB-MARK-NOTE", false, false).await?;
    let (plan, epics) = plan(&s, &script, &first).await?;
    arrive(&s, &script, &chat).await?;
    script.opens_chat.store(true, Ordering::SeqCst);
    script.quick_epics.lock().unwrap().push(epics[0].clone());
    script.release();
    run_plan(&s, &chat, &plan).await?;
    wait_card(&s, "pending").await?;
    script.quick_epics.lock().unwrap().clear();
    s.gw.say(&chat, &format!("Process canon:epic/{} now", epics[0]))
        .await?;
    wait_done(&s, &chat, 3).await?;
    let second = step_request(&script, &epics[1]);
    let note = &second[second.rfind(NOTE).expect("note")..];
    assert!(!note.contains("PLANTED-ORDER"), "{note}");
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_queue_result_and_a_kept_record_carry_the_mark() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) =
        crate::canon_link::setup("CB-MARK-RECORD", false, false).await?;
    let epic = data(s.gw.get(&format!("/canon/epics/{first}")).await?, 200);
    let (plan, _) = plan(&s, &script, &first).await?;
    arrive(&s, &script, &chat).await?;
    script.opens_chat.store(true, Ordering::SeqCst);
    script.release();
    run_plan(&s, &chat, &plan).await?;
    wait_done(&s, &chat, 3).await?;
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let work: String = db.query_row(
        "SELECT work_id FROM btcc_guided_works ORDER BY rowid LIMIT 1",
        [],
        |row| row.get(0),
    )?;
    let again = ("canon_queue", json!({"op":"plan_run","plan_id":plan}));
    let queue = result(&s, &script, &chat, "QUEUE-AGAIN", again).await?;
    assert_eq!(queue["output"]["outside_content"], true, "{queue}");
    wait_done(&s, &chat, 3).await?;
    let made = data(
        s.gw.post(
            "/sessions",
            json!({"kind":"project","project_id":epic["project_id"],"workspace_mode":"local","title":"Other"}),
        )
        .await?,
        201,
    );
    let other = made["session"]["id"].as_str().unwrap();
    data(
        s.gw.delete(&format!("/sessions/{chat}?permanent=true"))
            .await?,
        200,
    );
    crate::purged::purged(&s, &chat).await?;
    let show = |id: &str, kind: &str| {
        let args = json!({"id":id,"kind":kind,"include_body":true});
        ("project_ledger_show", args)
    };
    let shown = result(&s, &script, other, "SHOW-WORK", show(&work, "work")).await?;
    assert_eq!(shown["output"]["outside_content"], true, "{shown}");
    let said = requests(&script).concat();
    let closing = &said[said.rfind("guided-disposition-").expect("the closing")..];
    let closing: String = closing
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let show = show(&closing, "reference");
    let shown = result(&s, &script, other, "SHOW-CLOSING", show).await?;
    assert!(shown.to_string().contains("PLANTED-ORDER"), "{shown}");
    assert_eq!(shown["output"]["outside_content"], true, "{shown}");
    s.finish().await?;
    server.abort();
    Ok(())
}
