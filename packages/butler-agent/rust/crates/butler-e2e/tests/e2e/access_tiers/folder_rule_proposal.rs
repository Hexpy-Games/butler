use super::stub::{self, call};
use super::{approve, assert_counts, delivered, outputs, paused, read};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Scenario, Setup},
};
use butler_platform::{
    command_sandbox::{self, WINDOWS_SHELL},
    secure_fs::canonicalize,
};
use serde_json::{Value, json};
use std::path::Path;

fn propose(id: &str, folder: &Path, scope: &str, access: Value) -> Value {
    let mut args =
        json!({"kind":"folder_access","pattern":folder,"scope":scope,"reason":"Folder rule"});
    args["access"] = access;
    call(id, "propose_permission_rule", &args)
}

fn write(id: &str, path: &Path) -> Value {
    call(id, "write_file", &json!({"path":path,"content":id}))
}

async fn listed(s: &Scenario) -> Result<Vec<Value>, HarnessError> {
    Ok(
        s.gw.get("/authority-permissions").await?.data()["permissions"]
            .as_array()
            .unwrap()
            .clone(),
    )
}

async fn rules(s: &Scenario) -> Result<Vec<(String, String, String, String)>, HarnessError> {
    let mut rows: Vec<_> = listed(s)
        .await?
        .into_iter()
        .map(|row| {
            (
                row["capability"].as_str().unwrap().to_owned(),
                row["target"].as_str().unwrap().to_owned(),
                row["scope"].as_str().unwrap().to_owned(),
                row["effect"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    rows.sort();
    Ok(rows)
}

async fn approved(s: &Scenario, chat: &str, prompt: &str) -> Result<(), HarnessError> {
    let turn = paused(s, chat, prompt).await?;
    approve(s, chat, "allow", None).await?;
    delivered(s, chat, &turn).await
}

async fn denied(s: &Scenario, chat: &str, prompt: &str) -> Result<(), HarnessError> {
    let turn = paused(s, chat, prompt).await?;
    approve(s, chat, "deny", None).await?;
    delivered(s, chat, &turn).await
}

async fn ran(s: &Scenario, chat: &str, prompt: &str) -> Result<String, HarnessError> {
    let turn = s.gw.say_turn(chat, prompt).await?;
    delivered(s, chat, &turn).await?;
    assert_counts(s, &turn, 0, 0)?;
    Ok(turn)
}

async fn revoke(s: &Scenario, rows: &[&Value]) -> Result<(), HarnessError> {
    let grants: Vec<_> = rows
        .iter()
        .map(|row| json!({"grant_ref":row["grant_ref"],"session_id":row["session_id"]}))
        .collect();
    let reply =
        s.gw.post("/authority-permissions/revoke", json!({"grants":grants}))
            .await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    Ok(())
}

#[tokio::test]
async fn folder_rules_from_chat_apply_per_kind() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("FOLDER-RULE-CHAT")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let parent = setup.sandbox.home.join("project");
    let docs = setup.sandbox.home.join("Docs");
    std::fs::create_dir_all(&parent)?;
    std::fs::create_dir_all(&docs)?;
    std::fs::write(docs.join("a.txt"), "docs-marker")?;
    let canonical_docs = canonicalize(&docs)?;
    let data = setup.sandbox.data.clone();
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &parent).await?;
    let p1 = "Under ~/Docs, don't ask before reading, but always ask before writing or editing.";
    let p2 = "Add that rule.";
    let p3 = "Allow writes here in this chat.";
    script.rounds.lock().unwrap().extend([
        ("Write w0.".into(), vec![write("w0", &docs.join("w0.txt"))]),
        (
            p1.into(),
            vec![json!([
                propose("conflict", &docs, "always", json!({"write":"ask","command":"allow"})),
                propose("data", &data, "always", json!({"read":"allow"})),
                propose("rule", &docs, "always", json!({"read":"allow","write":"ask"})),
            ])],
        ),
        ("Allow reads and commands.".into(), vec![propose("late", &docs, "always", json!({"read":"allow","command":"allow"}))]),
        (p2.into(), vec![propose("rule2", &docs, "always", json!({"read":"allow","write":"ask"}))]),
        (p3.into(), vec![propose("chat", &docs, "conversation", json!({"write":"allow"}))]),
        ("Allow commands here.".into(), vec![propose("cmd", &docs, "always", json!({"command":"allow"}))]),
        ("Read a.".into(), vec![read("ra", &docs.join("a.txt").to_string_lossy())]),
        ("Write w2.".into(), vec![write("w2", &docs.join("w2.txt"))]),
        ("Write w3.".into(), vec![write("w3", &docs.join("w3.txt"))]),
        ("Touch c.".into(), vec![call("t", "run_command", &json!({"command":"touch c.txt","cwd":docs,"state_effect":"mutation","summary":"Touch"}))]),
        // The folder it writes outside the project is declared; a saved ask over it still asks.
        ("Touch d.".into(), vec![call("d", "run_command", &json!({"command":"touch \"$HOME/Docs/d.txt\"","cwd":parent.join("작업 Project"),"folders":[{"path":docs,"access":"write"}],"state_effect":"mutation","summary":"Touch"}))]),
    ]);

    let turn = paused(&s, &chat, "Write w0.").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert_eq!(
        cards[0]["approval"]["operation"]["write_folders"],
        json!([canonical_docs])
    );
    approve(&s, &chat, "allow", Some("always")).await?;
    delivered(&s, &chat, &turn).await?;
    assert!(docs.join("w0.txt").exists());

    let turn = paused(&s, &chat, p1).await?;
    let requests = script.requests_for(p1);
    assert!(
        butler_e2e::e2e::chatgpt_wire::functions(requests.first().unwrap()).any(|tool| {
            tool["name"] == "propose_permission_rule"
                && tool["parameters"]["properties"]["kind"]["enum"]
                    .as_array()
                    .is_some_and(|kinds| kinds.contains(&json!("folder_access")))
        })
    );
    let cards = s.gw.approval_requests(&chat).await?;
    assert_eq!(cards.len(), 1);
    let operation = &cards[0]["approval"]["operation"];
    assert_eq!(
        operation["permission_rule"],
        json!({"kind":"folder_access","scope":"always","reason":"Folder rule","access":{"read":"allow","write":"ask","command":"ask"}})
    );
    assert_eq!(operation["allow_conversation"], false);
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &turn).await?;
    let output = outputs(&s, &chat, &turn, &script, p1).await?.join("\n");
    assert!(output.contains("rule_access_conflict"), "{output}");
    assert!(output.contains("folder_protected"), "{output}");
    let target = canonical_docs.to_string_lossy();
    assert_eq!(
        rules(&s).await?,
        [(
            "write_file".into(),
            target.to_string(),
            "always".into(),
            "allow".into()
        )],
    );

    let commands =
        command_sandbox::project_write_available() && command_sandbox::folder_write_available();
    let late = if commands {
        let body = json!({"kind":"project","workspace_mode":"local","title":"Second chat",
            "project_id":s.gw.get("/projects").await?.data()["projects"][0]["id"]});
        let second = s.gw.post("/sessions", body).await?.data()["session"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let turn = paused(&s, &second, "Allow reads and commands.").await?;
        Some((second, turn))
    } else {
        None
    };
    approved(&s, &chat, p2).await?;
    assert_eq!(
        rules(&s).await?,
        [
            (
                "read_file".into(),
                target.to_string(),
                "always".into(),
                "allow".into()
            ),
            (
                "run_command".into(),
                target.to_string(),
                "always".into(),
                "ask".into()
            ),
            (
                "write_file".into(),
                target.to_string(),
                "always".into(),
                "ask".into()
            ),
        ],
    );
    if let Some((second, turn)) = late {
        let saved = rules(&s).await?;
        approve(&s, &second, "allow", None).await?;
        delivered(&s, &second, &turn).await?;
        let output = outputs(&s, &second, &turn, &script, "Allow reads and commands.")
            .await?
            .join("\n");
        assert!(output.contains("rule_command_conflict"), "{output}");
        assert!(output.contains("partly_added"), "{output}");
        assert_eq!(rules(&s).await?, saved);
    }
    let turn = ran(&s, &chat, p3).await?;
    let output = outputs(&s, &chat, &turn, &script, p3).await?.join("\n");
    assert!(output.contains("rule_ask_exists"), "{output}");

    let saved = rules(&s).await?;
    let turn = ran(&s, &chat, "Allow commands here.").await?;
    let output = outputs(&s, &chat, &turn, &script, "Allow commands here.")
        .await?
        .join("\n");
    assert!(output.contains("rule_command_conflict"), "{output}");
    assert_eq!(rules(&s).await?, saved);

    let turn = ran(&s, &chat, "Read a.").await?;
    let output = outputs(&s, &chat, &turn, &script, "Read a.")
        .await?
        .join("\n");
    assert!(output.contains("docs-marker"), "{output}");

    let turn = paused(&s, &chat, "Write w2.").await?;
    let cards = s.gw.approval_requests(&chat).await?;
    assert_eq!(cards[0]["reason"], "authority.folderAskReason");
    let operation = &cards[0]["approval"]["operation"];
    assert!(operation.get("write_folders").is_none());
    assert_eq!(operation["allow_conversation"], false);
    approve(&s, &chat, "deny", None).await?;
    delivered(&s, &chat, &turn).await?;
    assert!(!docs.join("w2.txt").exists());

    let reply =
        s.gw.patch(
            &format!("/sessions/{chat}/controls"),
            json!({"access_mode":"full_access"}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    denied(&s, &chat, "Write w3.").await?;
    assert!(!docs.join("w3.txt").exists());
    denied(&s, &chat, "Touch c.").await?;
    assert!(!docs.join("c.txt").exists());
    if !WINDOWS_SHELL {
        denied(&s, &chat, "Touch d.").await?;
        assert!(!docs.join("d.txt").exists());
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn ask_rules_hold_in_the_project_and_nearest_folder_wins() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("FOLDER-RULE-NEAREST")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let parent = setup.sandbox.home.join("project");
    std::fs::create_dir_all(&parent)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &parent).await?;
    let project = parent.join("작업 Project");
    let sub = project.join("sub");
    let deep = sub.join("deep");
    std::fs::create_dir_all(&deep)?;
    let r = json!({"path":project.join("r.txt"),"content":"r"});
    script.rounds.lock().unwrap().extend([
        ("Write r.".into(), vec![call("r1", "write_file", &r)]),
        ("Write r again.".into(), vec![call("r2", "write_file", &r)]),
        ("Ask in project.".into(), vec![propose("p", &project, "always", json!({"write":"ask"}))]),
        ("Write r once more.".into(), vec![call("r3", "write_file", &r)]),
        ("Allow in sub.".into(), vec![propose("s", &sub, "always", json!({"write":"allow"}))]),
        ("Ask in deep.".into(), vec![propose("d", &deep, "always", json!({"write":"ask"}))]),
        ("Write a.".into(), vec![write("a", &project.join("a.txt"))]),
        ("Write b.".into(), vec![write("b", &sub.join("b.txt"))]),
        ("Write c.".into(), vec![write("c", &deep.join("c.txt"))]),
        ("Write a2.".into(), vec![write("a2", &project.join("a2.txt"))]),
        ("Remove sub.".into(), vec![call("rm", "run_command", &json!({"command":"rm -rf sub","cwd":project,"state_effect":"mutation","summary":"Remove"}))]),
    ]);

    let turn = paused(&s, &chat, "Write r.").await?;
    approve(&s, &chat, "allow", Some("conversation")).await?;
    delivered(&s, &chat, &turn).await?;
    ran(&s, &chat, "Write r again.").await?;

    approved(&s, &chat, "Ask in project.").await?;
    assert!(
        !listed(&s)
            .await?
            .iter()
            .any(|row| { row["capability"] == "write_file" && row["scope"] == "conversation" })
    );
    denied(&s, &chat, "Write r once more.").await?;

    let reply =
        s.gw.patch(
            &format!("/sessions/{chat}/controls"),
            json!({"access_mode":"auto"}),
        )
        .await?;
    assert_eq!(reply.status, 200, "{reply:?}");
    approved(&s, &chat, "Allow in sub.").await?;
    approved(&s, &chat, "Ask in deep.").await?;
    denied(&s, &chat, "Write a.").await?;
    assert!(!project.join("a.txt").exists());
    ran(&s, &chat, "Write b.").await?;
    assert!(sub.join("b.txt").exists());
    denied(&s, &chat, "Write c.").await?;
    assert!(!deep.join("c.txt").exists());

    let target = json!(canonicalize(&project)?);
    let rows = listed(&s).await?;
    let asks: Vec<_> = rows
        .iter()
        .filter(|row| row["target"] == target && row["effect"] == "ask")
        .collect();
    let mut kinds: Vec<_> = asks
        .iter()
        .map(|row| row["capability"].as_str().unwrap())
        .collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["run_command", "write_file"]);
    revoke(&s, &asks).await?;
    ran(&s, &chat, "Write a2.").await?;
    assert!(project.join("a2.txt").exists());

    if !WINDOWS_SHELL && command_sandbox::project_write_available() {
        denied(&s, &chat, "Remove sub.").await?;
        assert!(deep.exists());
    }
    s.finish().await?;
    server.abort();
    Ok(())
}

#[tokio::test]
async fn connector_event_turn_cannot_propose_rules() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("FOLDER-RULE-EVENT")?
        .access(Access::AskExceptReads)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let parent = setup.sandbox.home.join("project");
    let docs = setup.sandbox.home.join("Docs");
    std::fs::create_dir_all(&parent)?;
    std::fs::create_dir_all(&docs)?;
    let mut s = setup.start().await?;
    let chat = crate::project_workspace::stub::bind_project(&mut s, &parent).await?;
    let connection =
        rusqlite::Connection::open(s.sandbox.data.join("app-server/butler-client.sqlite"))?;
    connection.execute("INSERT INTO app_connector_deliveries(id,account,payload,created_at,admitted_at) VALUES('rule-event','acct','{}',0,'done')", [])?;
    drop(connection);

    let p4 = "Remember this folder rule.";
    script.rounds.lock().unwrap().insert(
        p4.into(),
        vec![json!([
            propose("ev", &docs, "always", json!({"read":"allow"})),
            call("pre", "propose_permission_rule", &json!({"effect":"allow","kind":"command_prefix","pattern":"git status","scope":"always","reason":"r"})),
        ])],
    );
    let accepted =
        s.gw.send_message(json!({"chat_id":chat,"text":p4,"client_message_id":"rule-event"}))
            .await?;
    let turn = s.gw.accepted_turn(&accepted).await?;
    delivered(&s, &chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    let output = outputs(&s, &chat, &turn, &script, p4).await?;
    assert_eq!(output.len(), 2, "{output:?}");
    assert!(
        output
            .iter()
            .all(|item| item.contains("rule_proposal_untrusted_turn")),
        "{output:?}"
    );
    assert_eq!(rules(&s).await?, []);
    s.finish().await?;
    server.abort();
    Ok(())
}
