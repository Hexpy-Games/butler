//! Exact same-turn grants after reading outside content.
use std::{sync::Arc, time::Duration};

use super::authority::{approve, delivered, outputs, paused};
use super::stub::{self, Script, call};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    gateway::turn_state,
    scenario::{Access, Scenario, Setup},
};
use serde_json::{Value, json};
use tokio::task::JoinHandle;

async fn setup(
    access: Access,
) -> Result<(Scenario, String, Arc<Script>, JoinHandle<()>), HarnessError> {
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("TURN-GRANT")?
        .access(access)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let folder = setup.sandbox.home.join("proj");
    std::fs::create_dir_all(&folder)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &folder).await?;
    let config_path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&std::fs::read(&config_path)?)?;
    config["webSearch"] =
        json!({"provider":"mock", "readerBackend":"disabled", "planning":{"enabled":false}});
    std::fs::write(config_path, serde_json::to_vec(&config)?)?;
    crate::mcp_support::add_server(&s, vec![]).await?;
    assert!(crate::mcp_support::healthy(
        &crate::mcp_support::probe(&s).await?
    ));
    Ok((s, chat, script, server))
}

async fn walk_turn(
    s: &Scenario,
    chat: &str,
    prompt: &str,
    actions: &[(&str, &str)],
) -> Result<(String, Vec<String>), HarnessError> {
    tokio::time::timeout(Duration::from_secs(60), async {
        let turn = s.gw.say_turn(chat, prompt).await?;
        let mut seen = Vec::new();
        loop {
            let state =
                s.gw.wait_turn(
                    chat,
                    &turn,
                    &["waiting_for_form", "delivered"],
                    Duration::from_secs(60),
                )
                .await?;
            if turn_state(&state) == "delivered" {
                return Ok((turn, seen));
            }
            let cards = s.gw.approval_requests(chat).await?;
            if cards.is_empty() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            for card in cards {
                let reference = card["request_ref"].as_str().unwrap();
                let source = card["source_call_id"].as_str().unwrap();
                let id: String = {
                    let db = rusqlite::Connection::open(
                        s.sandbox.data.join("agent-runtime/btcc.sqlite"),
                    )?;
                    db.query_row(
                        "SELECT json_extract(authority_continuation_json, '$.batch.calls[' ||
                        json_extract(authority_continuation_json, '$.batch.nextCallIndex') || '].id')
                     FROM btcc_turns WHERE turn_id=?1
                        AND json_extract(authority_continuation_json, '$.requestRef')=?2
                        AND json_extract(authority_continuation_json, '$.callId')=?3",
                        rusqlite::params![turn, reference, source],
                        |row| row.get(0),
                    )?
                };
                assert_eq!(card["reason"], "authority.taintReason", "{id}");
                let action = actions
                    .iter()
                    .find(|(call_id, _)| *call_id == id)
                    .map_or("allow", |(_, action)| *action);
                seen.push(id);
                let reply =
                    s.gw.post(
                        &format!("/authority-requests/{reference}/{action}?session_id={chat}"),
                        json!({"scope":"once"}),
                    )
                    .await?;
                assert_eq!(reply.status, 202, "{reply:?}");
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("Turn did not finish within 60 seconds\n{}", s.agent.logs()))
}

#[tokio::test]
async fn an_allowed_call_is_not_asked_twice_after_outside_content() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, chat, script, server) = setup(Access::Auto).await?;
    let echo = |id, arguments: Value| {
        call(
            id,
            "call_mcp_tool",
            &json!({"server_id":"e2e","tool_name":"e2e_echo","arguments":arguments}),
        )
    };
    let query = "x ".repeat(65);
    let remote = json!({"command":"echo remote","summary":"Check remote","state_effect":"remote_observation"});
    let mut renamed = remote.clone();
    renamed["summary"] = json!("Check again");
    let mut other = remote.clone();
    other["command"] = json!("echo other");
    let mut uncontained = remote.clone();
    uncontained["sandbox"] = json!("none");
    let clean = "Call the connector.";
    let repeat = "Search, then repeat the calls.";
    let next = "Search and call the connector again.";
    script.rounds.lock().unwrap().extend([
        (clean.into(), vec![echo("clean-echo", json!({}))]),
        (
            repeat.into(),
            vec![
                call("outside", "web_search", &json!({"query":"research"})),
                echo("echo1", json!({})),
                echo("echo2", json!({})),
                echo("echo3", json!({"text":"different"})),
                call("search1", "web_search", &json!({"query":query})),
                call("search2", "web_search", &json!({"query":query})),
                call(
                    "search3",
                    "web_search",
                    &json!({"query":query,"allowed_domains":["example.com"]}),
                ),
                call("net1", "run_command", &remote),
                call("net2", "run_command", &renamed),
                call("net3", "run_command", &other),
                call("net4", "run_command", &uncontained),
                call(
                    "outside-more",
                    "web_search",
                    &json!({"query":"research more"}),
                ),
                echo("echo4", json!({})),
                call("net5", "run_command", &remote),
            ],
        ),
        (
            next.into(),
            vec![
                call("outside-next", "web_search", &json!({"query":"research"})),
                echo("next-echo", json!({})),
            ],
        ),
    ]);
    let turn = paused(&s, &chat, clean).await?;
    approve(&s, &chat, "allow", Some("conversation")).await?;
    delivered(&s, &chat, &turn).await?;
    let (turn, seen) = walk_turn(&s, &chat, repeat, &[]).await?;
    assert_eq!(
        seen,
        [
            "echo1", "echo3", "search1", "search3", "net1", "net3", "net4"
        ]
    );
    let results = outputs(&s, &chat, &turn, &script, repeat).await?;
    assert_eq!(results.len(), 14);
    for result in results {
        let value: Value = serde_json::from_str(&result)?;
        let body = value
            .get("output")
            .filter(|v| v.is_object())
            .unwrap_or(&value);
        assert_eq!(body["ok"], true, "{result}");
    }
    assert_eq!(walk_turn(&s, &chat, next, &[]).await?.1, ["next-echo"]);
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn refused_and_unsandboxed_calls_are_asked_every_time() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, chat, script, server) = setup(Access::Auto).await?;
    let open = json!({"command":"echo open","summary":"Run open","state_effect":"mutation","sandbox":"none"});
    let net = json!({"command":"echo refused","summary":"Check remote","state_effect":"remote_observation"});
    let prompt = "Search and repeat the commands.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![
            call("outside", "web_search", &json!({"query":"research"})),
            call("open1", "run_command", &open),
            call("open2", "run_command", &open),
            call("net1", "run_command", &net),
            call("net2", "run_command", &net),
            call("net3", "run_command", &net),
        ],
    );
    assert_eq!(
        walk_turn(&s, &chat, prompt, &[("net1", "deny")]).await?.1,
        ["open1", "open2", "net1", "net2", "net3"]
    );
    let reply =
        s.gw.patch("/settings", json!({"command_sandbox_enabled":false}))
            .await?;
    assert_eq!(reply.status, 200);
    let prompt = "Search and repeat the commands with isolation off.";
    let net = json!({"command":"echo isolated-off","summary":"Check remote","state_effect":"remote_observation"});
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![
            call("outside", "web_search", &json!({"query":"research"})),
            call("net1", "run_command", &net),
            call("net2", "run_command", &net),
        ],
    );
    assert_eq!(walk_turn(&s, &chat, prompt, &[]).await?.1, ["net1", "net2"]);
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn a_network_command_grant_follows_the_mode() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (access, expected) in [
        (Access::AskExceptReads, &["net1"][..]),
        (Access::AskAlways, &["net1", "net2"][..]),
    ] {
        let (s, chat, script, server) = setup(access).await?;
        let prompt = "Search and repeat the remote command.";
        let net = json!({"command":"echo remote","summary":"Check remote","state_effect":"remote_observation"});
        script.rounds.lock().unwrap().insert(
            prompt.into(),
            vec![
                call("outside", "web_search", &json!({"query":"research"})),
                call("net1", "run_command", &net),
                call("net2", "run_command", &net),
            ],
        );
        assert_eq!(walk_turn(&s, &chat, prompt, &[]).await?.1, expected);
        s.finish().await?;
        server.abort();
    }
    Ok(())
}
