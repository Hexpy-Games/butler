//! Project Work continuation must feed plan errors back and settle the child turn.
use super::stub::{project_session, wait_project_result};
use super::*;
use std::sync::atomic::Ordering;

#[tokio::test]
async fn blocked_project_followup_rejected_plan_reaches_terminal() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(false).await?;
    script.blocked.store(true, Ordering::SeqCst);
    script.routed.store(true, Ordering::SeqCst);
    script.hold_revision.store(true, Ordering::SeqCst);
    let s = Setup::new("PROJECT-FOLLOWUP-PLAN-REJECTION")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (project_id, parent) = project_session(&s).await?;
    let parent = parent.as_str();
    s.turn(parent, stub::OWNER).await?;
    let first = wait_project_result(&s, parent, None).await?;
    assert_eq!(first["result"]["status"], "blocked", "{first}");
    assert_eq!(first["approved_plan_revision"], 1, "{first}");
    let project_id = project_id.as_str();
    let work_id = script.work.lock().unwrap().clone();
    let ledger = s
        .sandbox
        .data
        .join("project-ledger/projects")
        .join(project_id);
    let manifest_path = ledger.join("work").join(&work_id).join("work.md");
    let original = record(&manifest_path)?;
    let disposition_id = original["latestDispositionRevisionId"].as_str().unwrap();
    let disposition_path = ledger
        .join("references")
        .join(format!("{disposition_id}.md"));
    let disposition_bytes = std::fs::read(&disposition_path)?;
    let old_disposition = record(&disposition_path)?;
    assert_eq!(old_disposition["disposition"]["disposition"], "blocked");
    assert_eq!(
        old_disposition["disposition"]["materialFingerprint"],
        original["materialFingerprint"]
    );
    *script.relation.lock().unwrap() = first["relation"]["relation_id"].as_str().unwrap().into();
    let (_, turn) = s.turn(parent, stub::FOLLOWUP).await?;
    assert_eq!(turn["state"], "delivered");
    tokio::time::timeout(Duration::from_secs(30), script.held.notified())
        .await
        .expect("revised plan must remain readable before its new review");
    let revised = record(&manifest_path)?;
    let feedback = {
        let requests = script.requests.lock().unwrap();
        requests
            .last()
            .and_then(|body| body["input"].as_array())
            .and_then(|items| items.iter().rev().find_map(|item| item["output"].as_str()))
            .map(str::to_owned)
    };
    assert_eq!(revised["planRevision"], 2, "{revised}\n{feedback:?}");
    assert_eq!(revised["status"], "open");
    assert_eq!(revised["currentStage"], "planning");
    assert!(
        revised["latestDispositionRevisionId"].is_null(),
        "{revised}"
    );
    assert_eq!(revised["dispositionRevision"], 1);
    assert_ne!(
        revised["materialFingerprint"],
        original["materialFingerprint"]
    );
    let view =
        s.gw.get(&format!(
            "/session-view?session_id={}",
            first["session_id"].as_str().unwrap()
        ))
        .await?;
    assert_eq!(view.status, 200, "{view:?}");
    assert!(
        view.data()["approved_plan_revision"].is_null(),
        "old approval authorized revised plan: {view:?}"
    );
    assert_eq!(std::fs::read(&disposition_path)?, disposition_bytes);
    assert_history(&s, project_id, &work_id, disposition_id).await?;
    script.release.notify_one();
    let second = wait_project_result(&s, parent, Some(&first)).await?;
    assert_eq!(second["session_id"], first["session_id"]);
    assert_eq!(second["result"]["status"], "success", "{second}");
    assert_terminal(&s, &second).await?;
    assert_eq!(std::fs::read(&disposition_path)?, disposition_bytes);
    let settled = record(&manifest_path)?;
    assert_eq!(settled["dispositionRevision"], 2);
    assert_ne!(
        settled["latestDispositionRevisionId"],
        original["latestDispositionRevisionId"]
    );
    assert_history(&s, project_id, &work_id, disposition_id).await?;
    let requests = script.requests.lock().unwrap().clone();
    let messages: Vec<_> = requests
        .iter()
        .filter(|body| {
            butler_e2e::e2e::matching::key("/v1/responses", body, &Default::default())
                .user_request
                .starts_with(stub::MESSAGE)
        })
        .collect();
    assert_eq!(messages.len(), 6, "{messages:?}\n{}", s.agent.logs());
    assert!(messages[2].to_string().contains("work_update_rejected"));
    assert!(
        !s.agent.logs().contains("Turn interrupted"),
        "{}",
        s.agent.logs()
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn project_work_rejections_name_the_next_step() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(false).await?;
    script.rejections.store(true, Ordering::SeqCst);
    let s = Setup::new("PROJECT-WORK-REJECTION-NEXT-STEP")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (_, session) = project_session(&s).await?;
    let (_, turn) = s.turn(&session, stub::MESSAGE).await?;
    assert_eq!(turn["state"], "delivered");

    let [started, checkpoint, plan] = {
        let requests = script.requests.lock().unwrap();
        ["message-0", "message-1", "message-2"].map(|call_id| {
            let item = requests
                .iter()
                .filter_map(|body| body["input"].as_array())
                .flatten()
                .find(|item| item["type"] == "function_call_output" && item["call_id"] == call_id)
                .unwrap_or_else(|| panic!("Missing output for {call_id}"));
            serde_json::from_str::<Value>(item["output"].as_str().unwrap()).unwrap()
        })
    };
    assert_eq!(started["output"]["ok"], true, "{started}");
    let work_id = started["output"]["work"]["work_id"].as_str().unwrap();
    assert_eq!(checkpoint["output"]["ok"], false, "{checkpoint}");
    assert_eq!(
        checkpoint["output"]["error"]["code"], "work_update_rejected",
        "{checkpoint}"
    );
    assert!(
        checkpoint["output"]["error"]["next_action"]
            .as_str()
            .is_some_and(|next| next.contains("replace_work_plan")),
        "{checkpoint}"
    );
    assert_eq!(
        plan["output"]["error"]["message"], "project_work_turn_already_bound",
        "{plan}"
    );
    assert!(
        plan["output"]["error"]["next_action"]
            .as_str()
            .is_some_and(|next| next.contains("start_new false") && next.contains(work_id)),
        "{plan}"
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

fn record(path: &std::path::Path) -> Result<Value, HarnessError> {
    let raw = std::fs::read_to_string(path)?;
    let (_, body) = raw.split_once("\n---\n").expect("Ledger frontmatter");
    Ok(serde_json::from_str(body.trim())?)
}

async fn assert_history(
    s: &Scenario,
    project: &str,
    work: &str,
    disposition: &str,
) -> Result<(), HarnessError> {
    let history =
        s.gw.get(&format!("/projects/{project}/dashboard/history?limit=100"))
            .await?;
    assert_eq!(history.status, 200, "{history:?}");
    assert_eq!(history.data()["ledgerUnavailable"], false, "{history:?}");
    let expected = format!("{work}|{disposition}");
    let entry = history.data()["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["source"]["id"] == expected)
        .expect("superseded disposition remains in public Ledger history");
    let revision = entry["source"]["revision"].as_str().unwrap();
    let source = s.gw.get(&format!("/projects/{project}/dashboard/source?kind=reference&id={work}%7C{disposition}&revision={revision}")).await?;
    assert_eq!(source.status, 200, "{source:?}");
    assert!(
        source.data()["markdown"]
            .as_str()
            .unwrap()
            .contains("Source unavailable"),
        "{source:?}"
    );
    Ok(())
}

async fn assert_terminal(s: &Scenario, child: &Value) -> Result<(), HarnessError> {
    let session = child["session_id"].as_str().unwrap();
    let turn = child["result"]["child_turn_id"].as_str().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let view =
            s.gw.get(&format!("/session-view?session_id={session}"))
                .await?;
        assert_eq!(view.status, 200, "{view:?}");
        let latest = &view.data()["latest_turn"];
        if latest["id"] == turn && latest["state"] == "delivered" {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "child turn did not settle: {view:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite")).unwrap();
    let state: String = db
        .query_row(
            "SELECT semantic_state FROM btcc_turns WHERE turn_id=?1",
            [turn],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(state, "delivered", "child turn must leave admitted state");
    Ok(())
}

/// Records are saved many times while the work runs. Every read of the history
/// in between is whole: a record already saved is in the log and in the list.
/// A log that is really broken is still reported, with its reason logged.
#[tokio::test]
async fn history_stays_whole_while_records_are_saved() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(false).await?;
    script.blocked.store(true, Ordering::SeqCst);
    script.records.store(20, Ordering::SeqCst);
    script.hold_records.store(true, Ordering::SeqCst);
    let s = Setup::new("PROJECT-HISTORY-WHILE-SAVING")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (project, parent) = project_session(&s).await?;
    let path = format!("/projects/{project}/dashboard/history?limit=100");
    let work = async {
        s.turn(&parent, stub::OWNER).await?;
        // The wait for the result starts at the last save, however long the saves took.
        let mut saved = 0;
        while tokio::time::timeout(Duration::from_secs(30), script.held.notified())
            .await
            .is_err()
        {
            let now = script.answered.load(Ordering::SeqCst);
            assert!(now > saved, "no save after {now}: {}", s.agent.logs());
            saved = now;
        }
        script.release.notify_one();
        wait_project_result(&s, &parent, None).await
    };
    let mut work = Box::pin(work);
    let mut seen = std::collections::BTreeSet::new();
    let (mut reads, mut settled) = (0, false);
    // One more read after the work has ended, so the last save is covered too.
    loop {
        let saved = script.answered.load(Ordering::SeqCst);
        let reply = tokio::select! {
            done = &mut work, if !settled => { done?; settled = true; continue; }
            reply = s.gw.get(&path) => reply?,
        };
        assert_eq!(reply.status, 200, "{reply:?}");
        let unavailable = reply.data()["ledgerUnavailable"] == true;
        // The project has no records until its first save.
        if reads == 0 && unavailable {
            assert!(!settled, "never readable: {}", s.agent.logs());
            continue;
        }
        assert!(!unavailable, "read {reads}: {}", s.agent.logs());
        let entries: std::collections::BTreeSet<_> = reply.data()["events"]
            .as_array()
            .unwrap()
            .iter()
            // A save of a whole record folder gives log entries new ids.
            .map(|event| {
                let entry = json!([event["at"], event["action"], event["source"]["id"]]);
                entry.to_string()
            })
            .collect();
        assert!(seen.is_subset(&entries), "read {reads} lost records");
        let listed = reply.data()["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event["source"]["kind"] == "spec")
            .count();
        assert!(listed >= saved, "read {reads}: {listed} of {saved} records");
        (seen, reads) = (entries, reads + 1);
        if settled {
            break;
        }
    }
    drop(work);
    let created = script.answered.load(Ordering::SeqCst);
    assert_eq!(created, 20, "{:?}", outputs(&script));
    assert!(reads > 10, "only {reads} reads overlapped the work");
    let ended = |entry: &String| entry.contains(r#""disposition""#);
    assert!(seen.iter().any(ended), "{seen:?}");
    let log = s
        .sandbox
        .data
        .join("project-ledger/projects")
        .join(&project)
        .join("ledger.jsonl");
    let mut bytes = std::fs::read(&log)?;
    bytes.extend_from_slice(b"{broken\n");
    std::fs::write(&log, bytes)?;
    let broken = s.gw.get(&path).await?;
    assert_eq!(broken.data()["ledgerUnavailable"], true, "{broken:?}");
    // The log file is written in the background.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let mut logs = String::new();
        for entry in std::fs::read_dir(s.sandbox.data.join("logs/agent/main"))? {
            logs += &std::fs::read_to_string(entry?.path())?;
        }
        if logs.contains("dashboard_history_incomplete") {
            break;
        }
        assert!(Instant::now() < deadline, "{logs}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

/// The outputs of the child's record calls, as the model received them.
fn outputs(script: &stub::Script) -> Vec<Value> {
    let requests = script.requests.lock().unwrap();
    requests
        .iter()
        .flat_map(|body| body["input"].as_array().into_iter().flatten())
        .filter(|item| {
            item["type"] == "function_call_output"
                && item["call_id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("record-"))
        })
        .cloned()
        .collect()
}

/// A save whose index cannot be written is reported as failed and changes nothing.
#[tokio::test]
async fn a_record_without_its_index_is_not_saved() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(false).await?;
    script.blocked.store(true, Ordering::SeqCst);
    script.records.store(1, Ordering::SeqCst);
    script.hold_records.store(true, Ordering::SeqCst);
    let s = Setup::new("PROJECT-RECORD-WITHOUT-INDEX")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (project, parent) = project_session(&s).await?;
    s.turn(&parent, stub::OWNER).await?;
    tokio::time::timeout(Duration::from_secs(30), script.held.notified())
        .await
        .expect("the child must reach its first record");
    let ledger = s
        .sandbox
        .data
        .join("project-ledger/projects")
        .join(&project);
    let index = ledger.join("index/project.json");
    std::fs::remove_file(&index)?;
    std::fs::create_dir_all(index.join("occupied"))?;
    let log = std::fs::read(ledger.join("ledger.jsonl"))?;
    script.release.notify_one();
    wait_project_result(&s, &parent, None).await?;
    let outputs = outputs(&script);
    let output = outputs.first().expect("the call must be answered")["output"].to_string();
    assert!(output.contains(r#"\"ok\":false"#), "{output}");
    assert!(!ledger.join("specs/record-0.md").exists(), "{output}");
    assert_eq!(std::fs::read(ledger.join("ledger.jsonl"))?, log);
    s.finish().await?;
    server.abort();
    Ok(())
}

/// An index saved with another folder name in its paths is still read, and is
/// rewritten when the records are next listed.
#[tokio::test]
async fn an_index_with_another_folder_name_is_read_and_rebuilt() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start(false).await?;
    script.blocked.store(true, Ordering::SeqCst);
    script.records.store(2, Ordering::SeqCst);
    script.list_records.store(true, Ordering::SeqCst);
    script.hold_records.store(true, Ordering::SeqCst);
    let s = Setup::new("PROJECT-INDEX-FOLDER-NAME")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .start()
        .await?;
    let (project, parent) = project_session(&s).await?;
    let path = format!("/projects/{project}/dashboard/history?limit=100");
    s.turn(&parent, stub::OWNER).await?;
    tokio::time::timeout(Duration::from_secs(30), script.held.notified())
        .await
        .expect("the child must reach the listing");
    let before = s.gw.get(&path).await?;
    assert_eq!(before.data()["ledgerUnavailable"], false, "{before:?}");
    assert!(before.data().to_string().contains("record-0"), "{before:?}");
    let index = s
        .sandbox
        .data
        .join("project-ledger/projects")
        .join(&project)
        .join("index/project.json");
    let (right, wrong) = (
        format!("project-ledger/projects/{project}/"),
        "project-ledger/projects/another-folder/",
    );
    let saved = std::fs::read_to_string(&index)?;
    assert!(saved.contains(&right), "{saved}");
    std::fs::write(&index, saved.replace(&right, wrong))?;
    let after = s.gw.get(&path).await?;
    assert_eq!(after.data()["ledgerUnavailable"], false, "{after:?}");
    let titles = |reply: &butler_e2e::e2e::gateway::Reply| {
        reply.data()["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|event| (event["id"].clone(), event["title"].clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(titles(&before), titles(&after));
    script.release.notify_one();
    wait_project_result(&s, &parent, None).await?;
    let output = outputs(&script).last().expect("the call must be answered")["output"].to_string();
    assert!(output.contains(&right), "{output}");
    assert!(!output.contains(wrong), "{output}");
    s.finish().await?;
    server.abort();
    Ok(())
}
