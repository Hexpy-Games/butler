use super::*;
use butler_e2e::e2e::{matching, sanitize::Placeholders};
use butler_turn::btcc::{
    storage::{
        OperationResultRepository, earlier_steps_sql, operation_result_page_sql,
        operation_result_through_sql, read_activated_storage_manifest,
    },
    *,
};
use rusqlite::{Connection, params};
use std::convert::identity;
use std::sync::{Arc, atomic::Ordering};

const HEADING: &str = "## Earlier steps of this Work";
const FIRST: &str = "EARLIER-STEP-000";
const UNFINISHED: &str = "EARLIER-STEP-UNFINISHED";
const WAITING: &str =
    "SELECT (SELECT CASE WHEN suspension_reason='waiting_for_worker' THEN turn_id END
              FROM btcc_turns WHERE session_id=?1 ORDER BY rowid LIMIT 1 OFFSET ?2)";
const DELIVERED: &str = "SELECT EXISTS(SELECT 1 FROM btcc_subsession_outbox o
              JOIN btcc_session_relations r ON r.relation_id=o.relation_id
              JOIN btcc_turns t ON t.session_id=o.parent_session_id
              AND json_extract(t.context_json, '$.subsessionResult.result_id')=o.result_id
              WHERE r.child_session_id=?1 AND o.status='delivered'
              AND t.semantic_state='delivered')";

fn database(s: &Scenario) -> Result<Connection, HarnessError> {
    Ok(Connection::open(
        s.sandbox.data.join("agent-runtime/btcc.sqlite"),
    )?)
}

async fn poll<T, R: rusqlite::types::FromSql>(
    s: &Scenario,
    sql: &str,
    params: impl rusqlite::Params + Copy,
    ready: impl Fn(R) -> Option<T>,
) -> Result<T, HarnessError> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let value = database(s)?.query_row(sql, params, |row| row.get(0))?;
        if let Some(value) = ready(value) {
            return Ok(value);
        }
        assert!(Instant::now() < deadline, "{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn turn(db: &Connection, session: &str, ordinal: i64) -> rusqlite::Result<String> {
    db.query_row(
        "SELECT turn_id FROM btcc_turns WHERE session_id=?1 ORDER BY rowid LIMIT 1 OFFSET ?2",
        params![session, ordinal],
        |row| row.get(0),
    )
}

fn work(db: &Connection, turn: &str) -> rusqlite::Result<Option<String>> {
    db.query_row(
        "SELECT (SELECT work_id FROM btcc_guided_turn_work_bindings WHERE turn_id=?1 AND is_current=1)",
        [turn],
        |row| row.get(0),
    )
}

struct Call {
    id: String,
    tool: String,
    raw: String,
    arguments: String,
    result: Option<String>,
    hash: Option<String>,
}

fn calls(db: &Connection, turn: &str) -> rusqlite::Result<Vec<Call>> {
    db.prepare(
        "SELECT call_id,tool_name,raw_arguments,arguments_json,result_json,result_sha256
        FROM btcc_guided_tool_calls WHERE turn_id=?1 ORDER BY rowid",
    )?
    .query_map([turn], |row| {
        Ok(Call {
            id: row.get(0)?,
            tool: row.get(1)?,
            raw: row.get(2)?,
            arguments: row.get(3)?,
            result: row.get(4)?,
            hash: row.get(5)?,
        })
    })?
    .collect()
}

async fn reader(
    s: &mut Scenario,
) -> Result<(BtccStorage, OperationResultReplayFactory), HarnessError> {
    s.agent.terminate().await?;
    let path = s.sandbox.data.join("agent-runtime/btcc.sqlite");
    let fixture = TestStorageFixture::activated();
    let mut config = fixture.config("earlier-steps-reader");
    config.activation.manifest_id = read_activated_storage_manifest(&path).unwrap();
    config.path = path;
    let storage = BtccStorage::open(config).await.unwrap();
    let factory = OperationResultReplayFactory::new(
        ExactResultReplaySelection {
            mode: ReplayMode::Available,
            exact_read_capability: true,
        },
        Arc::new(ToolJournalRepository::new(
            storage.clone(),
            Arc::new(|| "now".into()),
        )),
        Arc::new(OperationResultRepository::new(storage.clone(), None)),
    );
    Ok((storage, factory))
}

fn bind(
    factory: &OperationResultReplayFactory,
    db: &Connection,
    id: &str,
    session: &str,
) -> Result<Arc<dyn OperationResultRuntime>, HarnessError> {
    Ok(factory
        .bind(OperationResultScope {
            turn_id: id.into(),
            session_id: session.into(),
            turn_revision: 1,
            project_ref: None,
            work_id: work(db, id)?,
        })
        .unwrap()
        .unwrap())
}

fn prompt(body: &Value) -> String {
    body["input"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["role"] == "user")
        .filter_map(|item| {
            item["content"]
                .as_str()
                .or_else(|| item["content"][0]["text"].as_str())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn first_requests(script: &stub::Script, role: &str, prefix: &str) -> Vec<String> {
    script
        .requests
        .lock()
        .unwrap()
        .iter()
        .filter_map(|(actor, body)| {
            let key = matching::key("/codex/responses", body, &Placeholders::default());
            (actor == role
                && key.user_request.starts_with(prefix)
                && !key.round.iter().any(|kind| kind == "function_call_output"))
            .then(|| prompt(body))
        })
        .collect()
}

fn section(prompt: &str) -> (Option<usize>, Vec<&str>) {
    let section = prompt.split_once(HEADING).unwrap().1;
    let mut lines = section.lines().skip(1).skip_while(|line| line.is_empty());
    lines.next().unwrap();
    let next = lines.next().unwrap();
    let omitted = (!next.is_empty()).then(|| {
        next.split_once(" older steps are not listed here;")
            .unwrap()
            .0
            .parse()
            .unwrap()
    });
    (
        omitted,
        lines
            .skip(usize::from(omitted.is_some()))
            .take_while(|line| line.starts_with('{'))
            .collect(),
    )
}

async fn list(runtime: &dyn OperationResultRuntime, args: Value) -> Value {
    runtime.list_tool(args.as_object().unwrap()).await.unwrap()
}

fn assert_plans(db: &Connection) -> Result<(), HarnessError> {
    let journal_indexes = db
        .prepare("SELECT name FROM pragma_index_list('btcc_guided_tool_calls')")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for sql in [
        operation_result_page_sql(),
        operation_result_through_sql(),
        earlier_steps_sql(),
    ] {
        let mut stmt = db.prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?;
        let columns = vec![rusqlite::types::Null; stmt.parameter_count()];
        let plan = stmt
            .query_map(rusqlite::params_from_iter(columns), |row| {
                row.get::<_, String>(3)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for line in &plan {
            assert!(
                !line.starts_with("SEARCH ") || line.contains(" USING "),
                "{plan:?}"
            );
            assert!(
                !line.contains("USING INTEGER PRIMARY KEY (rowid>")
                    && !line.contains("USING INTEGER PRIMARY KEY (rowid<"),
                "{plan:?}"
            );
            if let Some(scanned) = line.strip_prefix("SCAN ") {
                assert!(
                    scanned == "CONSTANT ROW" || sql.contains(&format!("{scanned} AS ")),
                    "{plan:?}"
                );
            }
            for used in line
                .split_whitespace()
                .filter(|word| journal_indexes.iter().any(|name| name == *word))
            {
                assert!(
                    used == "idx_btcc_guided_tool_calls_turn"
                        || used.starts_with("sqlite_autoindex_btcc_guided_tool_calls_"),
                    "{plan:?}"
                );
            }
        }
    }
    Ok(())
}

#[tokio::test]
async fn result_turns_list_and_read_earlier_steps() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, script, server) = setup("EARLIER-STEPS", 2).await?;
    script.delegate_once.store(true, Ordering::SeqCst);
    script.own_steps.store(2, Ordering::SeqCst);
    s.gw.say("general", "Verify batch red").await?;
    let (session, workers_rows) = workers(&s, "general", 2).await?;
    started(&script, 2).await;
    let first: String = poll(&s, WAITING, (&session, 0), identity).await?;
    database(&s)?.execute(
        "INSERT INTO btcc_guided_tool_calls(call_id,turn_id,tool_name,raw_arguments,arguments_json,status,started_at)
         VALUES('unfinished-earlier-step',?1,'run_command',?2,?2,'cancelled','now')",
        params![first, json!({"command":format!("echo {UNFINISHED}")}).to_string()],
    )?;
    script.release("red-0");
    let worker_session = workers_rows[0]["session_id"].as_str().unwrap();
    closed(&s, worker_session).await?;
    let second: String = poll(&s, WAITING, (&session, 1), identity).await?;
    script.release("red-1");
    poll(&s, DELIVERED, [&session], |ok: bool| ok.then_some(())).await?;
    let (storage, factory) = reader(&mut s).await?;
    let db = database(&s)?;
    let third = turn(&db, &session, 2)?;
    for (role, body) in script.requests.lock().unwrap().iter() {
        let rendered = prompt(body);
        if role != "steward" {
            assert!(!rendered.contains(HEADING) && !rendered.contains("EARLIER-STEP-"));
        } else if !matching::key("/codex/responses", body, &Placeholders::default())
            .user_request
            .starts_with("Delegated result")
        {
            assert!(!rendered.contains(HEADING));
        }
    }
    let result_prompts = first_requests(&script, "steward", "Delegated result");
    assert_eq!(result_prompts.len(), 2);
    let initial = calls(&db, &first)?;
    let middle = calls(&db, &second)?;
    for (index, prompt) in result_prompts.iter().enumerate() {
        let (omitted, lines) = section(prompt);
        assert_eq!(omitted, None);
        let expected =
            initial.iter().chain(
                middle
                    .iter()
                    .take(if index == 0 { 0 } else { middle.len() }),
            );
        let lines = lines
            .iter()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(lines.len(), expected.clone().count());
        for (line, call) in lines.iter().zip(expected) {
            assert_eq!(line["tool"], call.tool);
            if call.tool == "run_command" {
                let request: Value = serde_json::from_str(&call.arguments).unwrap();
                assert_eq!(line["request"]["command"], request["command"]);
                if call.result.is_some() {
                    assert_eq!(line["status"], "completed");
                    assert!(line.get("stored_result").is_none());
                } else {
                    assert_eq!(line["status"], "cancelled");
                    assert_eq!(line["stored_result"], false);
                }
            }
        }
    }
    let runtime = bind(&factory, &db, &third, &session)?;
    let page = list(runtime.as_ref(), json!({"query":FIRST})).await;
    let entries = page["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["tool_name"], "run_command");
    let exact = entries[0]["exact_read"].as_object().unwrap();
    let command = initial
        .iter()
        .find(|call| call.arguments.contains(FIRST))
        .unwrap();
    for (source, expected) in [
        ("result", command.result.as_deref().unwrap()),
        ("request", command.raw.as_str()),
    ] {
        let mut args = exact.clone();
        args.insert("source".into(), source.into());
        let read = runtime.read_tool(&args).await.unwrap();
        assert_eq!(read["complete"], true);
        assert_eq!(read["data"], expected);
    }
    assert_eq!(
        list(runtime.as_ref(), json!({"query":UNFINISHED})).await["entries"],
        json!([])
    );
    let (parent, parent_turn): (String, String) = db.query_row(
        "SELECT parent_session_id,parent_turn_id FROM btcc_session_relations WHERE child_session_id=?1",
        [&session], |row| Ok((row.get(0)?,row.get(1)?)),
    )?;
    for (other, id) in [
        (parent.as_str(), parent_turn),
        (worker_session, turn(&db, worker_session, 0)?),
    ] {
        let runtime = bind(&factory, &db, &id, other)?;
        assert_eq!(
            list(runtime.as_ref(), json!({"query":FIRST})).await["entries"],
            json!([])
        );
        assert_eq!(
            runtime.read_tool(exact).await.unwrap_err().code(),
            "operation_result_missing_or_scope_mismatch"
        );
    }
    let origins: Vec<String> = db
        .prepare("SELECT DISTINCT origin_turn_id FROM btcc_guided_work_results WHERE work_id=?1")?
        .query_map([work(&db, &third)?.unwrap()], |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    assert_eq!(origins, [third]);
    assert_plans(&db)?;
    storage.close().await.unwrap();
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn long_work_states_what_is_left_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, script, server) = setup("EARLIER-STEPS-LONG", 1).await?;
    script.delegate_once.store(true, Ordering::SeqCst);
    script.own_steps.store(70, Ordering::SeqCst);
    script.own_step_pad.store(200, Ordering::SeqCst);
    s.gw.say("general", "Verify batch red").await?;
    let (session, _) = workers(&s, "general", 1).await?;
    started(&script, 1).await;
    let first: String = poll(&s, WAITING, (&session, 0), identity).await?;
    script.release("red-0");
    poll(&s, DELIVERED, [&session], |ok: bool| ok.then_some(())).await?;
    let (storage, factory) = reader(&mut s).await?;
    let db = database(&s)?;
    let initial = calls(&db, &first)?;
    let commands = initial
        .iter()
        .filter(|c| c.tool == "run_command")
        .collect::<Vec<_>>();
    assert_eq!(commands.len(), 70);
    let prompts = first_requests(&script, "steward", "Delegated result");
    let (omitted, lines) = section(&prompts[0]);
    assert!(lines.join("\n").len() <= 20_000);
    assert_eq!(omitted.unwrap() + lines.len(), initial.len());
    assert!(lines.iter().all(|line| !line.contains(FIRST)));
    let mut last = None;
    for line in &lines {
        let line: Value = serde_json::from_str(line).unwrap();
        if line["tool"] != "run_command" {
            continue;
        }
        let first = line["request"]["command"]["first"].as_str().unwrap();
        let step: usize = first["\"echo EARLIER-STEP-".len()..][..3].parse().unwrap();
        assert!(last.is_none_or(|last| last < step));
        last = Some(step);
        let source: Value = serde_json::from_str(&commands[step].arguments).unwrap();
        let command = source["command"].to_string();
        assert_eq!(
            line["request"]["command"],
            json!({"first":&command[..200],"bytes":command.len()})
        );
        assert_eq!(line["request"]["cwd"], source["cwd"]);
        assert_eq!(line["request"]["summary"], "Check value");
    }
    assert_eq!(last, Some(69));
    let id = turn(&db, &session, 1)?;
    let runtime = bind(&factory, &db, &id, &session)?;
    let mut cursor = Value::Null;
    let mut through = Value::Null;
    let mut ids = Vec::new();
    loop {
        let page = list(
            runtime.as_ref(),
            json!({"tool_name":"run_command","limit":10,"cursor":cursor,"through":through}),
        )
        .await;
        ids.extend(
            page["entries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|e| e["exact_read"]["result_ref"].as_str().unwrap().to_owned()),
        );
        let next = page["next_cursor"].clone();
        if next.is_null() {
            break;
        }
        cursor = next;
        through = page["through"].clone();
    }
    assert_eq!(
        ids,
        commands.iter().map(|c| c.id.as_str()).collect::<Vec<_>>()
    );
    storage.close().await.unwrap();
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn another_work_of_the_same_session_is_not_reached() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (mut s, script, server) = setup("EARLIER-STEPS-DIRECTION", 3).await?;
    script.delegate_once.store(true, Ordering::SeqCst);
    script.steer.store(true, Ordering::SeqCst);
    script.followup.store(true, Ordering::SeqCst);
    script.hold_worker_report.store(true, Ordering::SeqCst);
    s.gw.say("general", "Verify batch red").await?;
    let (steward, rows) = workers(&s, "general", 3).await?;
    started(&script, 2).await;
    script.release("red-0");
    tokio::time::timeout(Duration::from_secs(30), script.worker_reporting.wait())
        .await
        .unwrap();
    script.direction.add_permits(1);
    let deadline = Instant::now() + Duration::from_secs(30);
    while !script.steered.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "{}", s.agent.logs());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    script.worker_report_release.add_permits(1);
    script.release("red-1");
    tokio::time::timeout(Duration::from_secs(30), script.continued.wait())
        .await
        .unwrap();
    script.release("red-2");
    poll(&s, DELIVERED, [&steward], |ok: bool| ok.then_some(())).await?;
    let (storage, factory) = reader(&mut s).await?;
    let db = database(&s)?;
    let worker = rows[0]["session_id"].as_str().unwrap();
    let first = turn(&db, worker, 0)?;
    let resumed = turn(&db, worker, 1)?;
    assert!(resumed.starts_with("subsession-direction-turn-"));
    assert_ne!(work(&db, &first)?.unwrap(), work(&db, &resumed)?.unwrap());
    assert!(!first_requests(&script, "worker", "Verify the updated source")[0].contains(HEADING));
    let runtime = bind(&factory, &db, &resumed, worker)?;
    let old = calls(&db, &first)?;
    let page = list(runtime.as_ref(), json!({"limit":10})).await;
    assert!(page["entries"].as_array().unwrap().iter().all(|entry| {
        !old.iter()
            .any(|call| call.id == entry["exact_read"]["result_ref"])
    }));
    let call = old.iter().find(|call| call.hash.is_some()).unwrap();
    let args = json!({"result_ref":call.id,"sha256":call.hash,"offset":0,"length":32768});
    assert_eq!(
        runtime
            .read_tool(args.as_object().unwrap())
            .await
            .unwrap_err()
            .code(),
        "operation_result_missing_or_scope_mismatch"
    );
    storage.close().await.unwrap();
    s.finish().await?;
    server.abort();
    Ok(())
}
