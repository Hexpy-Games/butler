//! Exact same-turn grants after reading outside content.
use std::{sync::Arc, time::Duration};

use super::authority::{approve, assert_counts, delivered, outputs, paused};
use super::stub::{self, Script, call};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    gateway::turn_state,
    scenario::{Access, Scenario, Setup},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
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
    tainted: bool,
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
                assert_eq!(card["reason"] == "authority.taintReason", tainted, "{id}");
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
    let (turn, seen) = walk_turn(&s, &chat, repeat, &[], true).await?;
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
    assert_eq!(
        walk_turn(&s, &chat, next, &[], true).await?.1,
        ["next-echo"]
    );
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
        walk_turn(&s, &chat, prompt, &[("net1", "deny")], true)
            .await?
            .1,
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
    assert_eq!(
        walk_turn(&s, &chat, prompt, &[], true).await?.1,
        ["net1", "net2"]
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn only_auto_reuses_a_network_command_grant() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for access in [Access::AskExceptReads, Access::AskAlways] {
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
        assert_eq!(
            walk_turn(&s, &chat, prompt, &[], true).await?.1,
            ["net1", "net2"]
        );
        s.finish().await?;
        server.abort();
    }
    Ok(())
}

#[tokio::test]
async fn an_old_grant_does_not_open_an_uncontained_read_after_outside_content()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, chat, script, server) = setup(Access::Auto).await?;
    let first = "Run a command.";
    let clean = "Run a read command.";
    let outside = "Search and repeat the read command.";
    let old = json!({"command":"echo old","summary":"Read old","state_effect":"read_only","sandbox":"none"});
    script.rounds.lock().unwrap().extend([
        (
            first.into(),
            vec![call(
                "first",
                "run_command",
                &json!({"command":"echo first","summary":"Run first","state_effect":"mutation","sandbox":"none"}),
            )],
        ),
        (clean.into(), vec![call("old", "run_command", &old)]),
        (
            outside.into(),
            vec![
                call("outside", "web_search", &json!({"query":"research"})),
                call("old1", "run_command", &old),
                call("old2", "run_command", &old),
            ],
        ),
    ]);
    let turn = paused(&s, &chat, first).await?;
    approve(&s, &chat, "allow", None).await?;
    delivered(&s, &chat, &turn).await?;
    insert_old_grant(&s, "echo old")?;
    let (_, seen) = walk_turn(&s, &chat, clean, &[], false).await?;
    assert_eq!(seen, Vec::<String>::new());
    assert_eq!(
        walk_turn(&s, &chat, outside, &[], false).await?.1,
        ["old1", "old2"]
    );
    s.finish().await?;
    server.abort();
    Ok(())
}

fn insert_old_grant(s: &Scenario, command: &str) -> Result<(), HarnessError> {
    let db = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let (owner, workspace): (String, String) = db.query_row(
        "SELECT owner_session_id, workspace_path FROM btcc_authority_requests LIMIT 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let sha = |text: String| format!("{:x}", Sha256::digest(text.as_bytes()));
    let scope =
        sha(json!({"command":command,"kind":"command","stateEffect":"read_only"}).to_string());
    let reference = format!(
        "permission-{}",
        &sha(json!([owner, workspace, scope]).to_string())[..32]
    );
    db.execute(
        "INSERT INTO btcc_conversation_permissions VALUES(?1,?2,?3,?4,'t','d','2026-11-01T00:00:00Z',NULL)",
        rusqlite::params![reference, owner, workspace, scope],
    )?;
    Ok(())
}

#[tokio::test]
async fn with_isolation_off_only_a_joined_command_asks_after_outside_content()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (access, scope) in [
        (Access::Auto, None),
        (Access::AskExceptReads, Some("always")),
    ] {
        let (s, chat, script, server) = setup(access).await?;
        let reply =
            s.gw.patch("/settings", json!({"command_sandbox_enabled":false}))
                .await?;
        assert_eq!(reply.status, 200);
        let command = |id: &str, line: &str| {
            call(
                id,
                "run_command",
                &json!({"command":line,"state_effect":"mutation","summary":"Run command"}),
            )
        };
        let search = || call("outside", "web_search", &json!({"query":"research"}));
        for (prompt, line) in [
            ("Run a plain command.", "echo ok"),
            ("Run two commands.", "cd . && echo two"),
        ] {
            script
                .rounds
                .lock()
                .unwrap()
                .insert(prompt.into(), vec![command("first", line)]);
            let turn = paused(&s, &chat, prompt).await?;
            approve(&s, &chat, "allow", Some("conversation")).await?;
            delivered(&s, &chat, &turn).await?;
        }
        check_joined_lines(&s, &chat, &script, command, search()).await?;

        let clean = "Run joined commands without searching.";
        let outside = "Search and run the same joined commands twice.";
        let restore = "Run the plain command again.";
        let revoked = "Search and run the joined commands again.";
        script.rounds.lock().unwrap().extend([
            (clean.into(), vec![command("clean", "echo ok ; echo y")]),
            (
                outside.into(),
                vec![
                    search(),
                    command("z1", "echo ok ; echo z"),
                    command("z2", "echo ok ; echo z"),
                ],
            ),
            (restore.into(), vec![command("restore", "echo ok")]),
            (
                revoked.into(),
                vec![search(), command("revoked", "echo ok ; echo z")],
            ),
        ]);
        let (_, seen) = walk_turn(&s, &chat, clean, &[], false).await?;
        assert_eq!(seen, Vec::<String>::new());
        let turn = paused(&s, &chat, outside).await?;
        approve(&s, &chat, "allow", scope).await?;
        delivered(&s, &chat, &turn).await?;
        assert_counts(&s, &turn, 1, 0)?;

        let reply = s.gw.get("/authority-permissions").await?;
        assert_eq!(reply.status, 200);
        let grants: Vec<_> = reply.data()["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["target"] == "echo ok")
            .map(|row| json!({"grant_ref":row["grant_ref"],"session_id":row["session_id"]}))
            .collect();
        let reply =
            s.gw.post("/authority-permissions/revoke", json!({"grants":grants}))
                .await?;
        assert_eq!(reply.status, 200);
        let turn = paused(&s, &chat, restore).await?;
        approve(&s, &chat, "allow", Some("conversation")).await?;
        delivered(&s, &chat, &turn).await?;
        assert_eq!(
            walk_turn(&s, &chat, revoked, &[], false).await?.1,
            ["revoked"]
        );
        s.finish().await?;
        server.abort();
    }
    Ok(())
}

async fn check_joined_lines(
    s: &Scenario,
    chat: &str,
    script: &Script,
    command: impl Fn(&str, &str) -> Value,
    search: Value,
) -> Result<(), HarnessError> {
    let prompt = "Search and run command variants.";
    let mut calls = vec![
        search,
        command("same", "echo ok"),
        command("args", "echo ok more"),
        command("quoted", "echo ok \"a; b (c)\" 'd; e'"),
        command("format", "echo ok +%Y-%m-%d"),
        command("stream", "echo ok 2>&1"),
        command("quoted-pipe", "echo ok \"a | b\""),
        command("index", "echo ok $x[0]"),
        command("line", "cd . && echo two"),
    ];
    let joined = [
        ("semi", "echo ok ; echo x"),
        ("and", "echo ok && echo x"),
        ("pipe", "echo ok | sort"),
        ("newline", "echo ok\necho x"),
        ("subst", "echo ok $(echo x)"),
        ("subst-quoted", "echo ok \"$(echo x)\""),
        ("tick", "echo ok `echo x`"),
        ("hash", "echo ok @{a=hostname}"),
        ("redirect", "echo ok > out.txt"),
        ("stream-file", "echo ok >&2\u{a0}"),
        ("open-quote", "echo ok 'x"),
        ("escaped", "echo ok \\'; echo x\\'"),
        ("prefix", "cd . && echo three"),
    ];
    calls.extend(joined.map(|(id, line)| command(id, line)));
    script.rounds.lock().unwrap().insert(prompt.into(), calls);
    let mut expected = Vec::new();
    if !butler_platform::command_sandbox::quoted_operators_are_text() {
        expected.push("quoted-pipe");
        expected.push("index");
    }
    expected.extend(joined.map(|(id, _)| id));
    let actions: Vec<_> = expected.iter().map(|&id| (id, "deny")).collect();
    assert_eq!(
        walk_turn(s, chat, prompt, &actions, false).await?.1,
        expected
    );
    Ok(())
}
