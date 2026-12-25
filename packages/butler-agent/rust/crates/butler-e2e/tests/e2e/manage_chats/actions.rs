//! Changes without a card, refusals, partial failure and discovery.
use super::*;
use butler_e2e::e2e::gateway::TERMINAL;

async fn project(s: &Scenario) -> Result<String, HarnessError> {
    let reply =
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"Notes"}),
        )
        .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    Ok(reply.data()["project"]["id"].as_str().unwrap().into())
}

/// Runs one change from general without a card; returns the chat's App row.
async fn change(
    s: &Scenario,
    target: &str,
    call: &str,
    arguments: Value,
) -> Result<Value, HarnessError> {
    let turn = manage(s, "general", call, arguments).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let cards = s.gw.approval_requests("general").await?;
    assert!(cards.is_empty(), "{cards:?}");
    let results = results(s, call);
    assert_eq!(results[0]["ok"], true, "{results}");
    Ok(session(s, target)
        .await
        .unwrap_or_else(|| panic!("no chat {target}")))
}

async fn changes(
    s: &Scenario,
    mode: &str,
    first: &str,
    second: &str,
    project: &str,
) -> Result<(), HarnessError> {
    let title = format!("Renamed {mode}");
    let call = format!("rename-{mode}");
    let arguments = json!({"action":"rename","session_ids":[first],"title":title});
    let row = change(s, first, &call, arguments).await?;
    assert_eq!(row["title"], title.as_str(), "{row}");
    for (action, archived) in [("archive", true), ("unarchive", false)] {
        let call = format!("{action}-{mode}");
        let arguments = json!({"action":action,"session_ids":[first]});
        let row = change(s, first, &call, arguments).await?;
        assert_eq!(row["archived"], archived, "{row}");
    }
    let call = format!("move-in-{mode}");
    let arguments = json!({"action":"move","session_ids":[second],"project_id":project});
    let row = change(s, second, &call, arguments).await?;
    assert_eq!(row["project_id"], project, "{row}");
    let call = format!("move-out-{mode}");
    let arguments = json!({"action":"move","session_ids":[second]});
    let row = change(s, second, &call, arguments).await?;
    assert_eq!(row["project_id"], Value::Null, "{row}");
    Ok(())
}

async fn stops(s: &Scenario, mode: &str, target: &str) -> Result<(), HarnessError> {
    let text = format!("Hold this reply {mode}");
    let gate = s.provider()?.hold_turn_reply(&text);
    let running = s.gw.say_turn(target, &text).await?;
    until(async || {
        let requests = s.provider()?.requests();
        let seen = requests
            .iter()
            .any(|body| body["input"].to_string().contains(&text));
        Ok(seen.then_some(()).ok_or_else(|| "no model request".into()))
    })
    .await?;
    let call = format!("stop-{mode}");
    let arguments = json!({"action":"stop","session_ids":[target]});
    change(s, target, &call, arguments).await?;
    let turn =
        s.gw.wait_turn(target, &running, TERMINAL, Duration::from_secs(30))
            .await?;
    assert_eq!(turn_state(&turn), "cancelled", "{turn}");
    gate.release();
    Ok(())
}

#[tokio::test]
async fn ses_02_changes_run_without_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-02", Access::FullAccess).await?;
    let first = chat(&s, "Draft one").await?;
    let second = chat(&s, "Draft two").await?;
    let project = project(&s).await?;
    for access in [
        Access::AskAlways,
        Access::AskExceptReads,
        Access::Auto,
        Access::FullAccess,
    ] {
        let mode = access.as_str();
        s.patch_settings(json!({"access_mode":mode}), mode).await?;
        changes(&s, mode, &first, &second, &project).await?;
        stops(&s, mode, &first).await?;
    }
    s.finish().await
}

#[tokio::test]
async fn ses_02_read_only_refuses() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-02-READ-ONLY", Access::FullAccess).await?;
    let id = chat(&s, "Kept title").await?;
    let reply =
        s.gw.patch(
            "/sessions/general/controls",
            json!({"access_mode":"read_only"}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let arguments = json!({"action":"rename","session_ids":[id],"title":"Changed"});
    let turn = manage(&s, "general", "rename", arguments).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let cards = s.gw.approval_requests("general").await?;
    assert!(cards.is_empty(), "{cards:?}");
    let row = session(&s, &id).await.expect("chat row");
    assert_eq!(row["title"], "Kept title", "{row}");
    let result = stub::result(&s, "rename");
    let body = result
        .get("output")
        .filter(|value| value.is_object())
        .unwrap_or(&result);
    assert_eq!(body["error"]["code"], "disabled_tool", "{result}");
    s.finish().await
}

#[tokio::test]
async fn ses_02_ids_from_the_list_work() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-02-IDS", Access::FullAccess).await?;
    let id = chat(&s, "Draft one").await?;
    let listed = list(&s, "list", json!({"scope":"all_user_sessions"})).await?;
    let listed = row(&listed, &id).unwrap_or_else(|| panic!("no row for {id}: {listed}"));
    for key in ["conversation_session_id", "app_session_id"] {
        let target = listed[key]
            .as_str()
            .unwrap_or_else(|| panic!("no {key}: {listed}"));
        let title = format!("Renamed by {key}");
        let call = format!("rename-{key}");
        let arguments = json!({"action":"rename","session_ids":[target],"title":title});
        let renamed = change(&s, &id, &call, arguments).await?;
        assert_eq!(renamed["title"], title.as_str(), "{renamed}");
    }
    s.finish().await
}

fn entry<'a>(results: &'a Value, id: &str) -> &'a Value {
    results
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["session_id"] == id))
        .unwrap_or_else(|| panic!("no result for {id}: {results}"))
}

#[tokio::test]
async fn ses_07_one_failure_does_not_stop_the_rest() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-07", Access::FullAccess).await?;
    let a = chat(&s, "First errand").await?;
    let b = chat(&s, "Second errand").await?;
    let c = chat(&s, "Housekeeping").await?;
    let arguments = json!({"action":"delete","session_ids":[a,"general","missing-chat",b]});
    let turn = manage(&s, &c, "delete", arguments).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let results = results(&s, "delete");
    for id in [&a, &b] {
        assert_eq!(entry(&results, id)["ok"], true, "{results}");
        assert_eq!(session(&s, id).await, None);
    }
    for (id, code) in [
        ("general", "general_channel_protected"),
        ("missing-chat", "conversation_not_found"),
    ] {
        let failed = entry(&results, id);
        assert_eq!(failed["ok"], false, "{results}");
        assert_eq!(failed["error"]["code"], code, "{results}");
    }
    s.finish().await
}

#[tokio::test]
async fn ses_08_general_cannot_be_archived_deleted_or_moved() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-08", Access::FullAccess).await?;
    let other = chat(&s, "Housekeeping").await?;
    let project = project(&s).await?;
    for (origin, from) in [("other", other.as_str()), ("general", "general")] {
        for (action, arguments) in [
            (
                "archive",
                json!({"action":"archive","session_ids":["general"]}),
            ),
            (
                "delete",
                json!({"action":"delete","session_ids":["general"]}),
            ),
            (
                "move",
                json!({"action":"move","session_ids":["general"],"project_id":project}),
            ),
        ] {
            let call = format!("{origin}-{action}");
            let turn = manage(&s, from, &call, arguments).await?;
            assert_eq!(turn_state(&turn), "delivered", "{turn}");
            let results = results(&s, &call);
            assert_eq!(entry(&results, "general")["ok"], false, "{results}");
        }
    }
    let general = session(&s, "general").await.expect("general row");
    assert_eq!(general["archived"], false, "{general}");
    assert_eq!(general["project_id"], Value::Null, "{general}");
    s.finish().await
}

#[tokio::test]
async fn ses_09_search_finds_the_tools() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-09", Access::FullAccess).await?;
    for (call, query, tool) in [
        (
            "search-manage",
            "세션을 관리",
            "native:manage_conversation_sessions",
        ),
        (
            "search-korean",
            "채팅 목록",
            "native:list_conversation_sessions",
        ),
        (
            "search-english",
            "list chats",
            "native:list_conversation_sessions",
        ),
    ] {
        let turn = ask(&s, "general", call, "tool_search", json!({"query":query})).await?;
        assert_eq!(turn_state(&turn), "delivered", "{turn}");
        let result = stub::result(&s, call);
        let body = result
            .get("output")
            .filter(|value| value.is_object())
            .unwrap_or(&result);
        let found = body["results"].as_array().expect("search results");
        assert!(
            found.iter().take(2).any(|item| item["id"] == tool),
            "{result}"
        );
    }
    s.finish().await
}

#[tokio::test]
async fn ses_02_delete_with_failed_cleanup_reports_done() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("SES-02-CLEANUP", Access::FullAccess).await?;
    let id = chat(&s, "Finished errand").await?;
    let app = rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    app.execute_batch(
        "CREATE TRIGGER fail_cleanup BEFORE DELETE ON app_canon_session_deletes \
         BEGIN SELECT RAISE(ABORT,'injected'); END;",
    )?;
    let arguments = json!({"action":"delete","session_ids":[id]});
    let turn = manage(&s, "general", "delete", arguments).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    let results = results(&s, "delete");
    assert_eq!(results[0]["ok"], true, "{results}");
    assert_eq!(results[0]["title"], "Finished errand", "{results}");
    assert_eq!(session(&s, &id).await, None);
    // The injected failure was met: its receipt was not removed.
    let left: i64 = app.query_row(
        "SELECT count(*) FROM app_canon_session_deletes",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(left, 1);
    s.finish().await
}
