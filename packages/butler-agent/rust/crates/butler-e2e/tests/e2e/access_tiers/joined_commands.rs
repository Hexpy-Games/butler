use super::authority::{approve, assert_counts, delivered, paused};
use super::stub::{Script, call};
use super::turn_grants::{setup, walk_turn};
use butler_e2e::e2e::{
    HarnessError,
    scenario::{Access, Scenario},
};
use serde_json::{Value, json};

#[tokio::test]
async fn only_a_joined_command_asks_after_outside_content() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (access, scope, isolation) in [
        (Access::Auto, None, false),
        (Access::AskExceptReads, Some("always"), false),
        (Access::Auto, None, true),
    ] {
        let (s, chat, script, server) = setup(access).await?;
        if !isolation {
            let reply =
                s.gw.patch("/settings", json!({"command_sandbox_enabled":false}))
                    .await?;
            assert_eq!(reply.status, 200);
        }
        let command = |id: &str, line: &str| {
            let mut args =
                json!({"command":line,"state_effect":"mutation","summary":"Run command"});
            if isolation {
                args["sandbox"] = json!("none");
            }
            call(id, "run_command", &args)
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
        let (_, seen) = walk_turn(&s, &chat, clean, &[], &[]).await?;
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
            walk_turn(&s, &chat, revoked, &[], &[]).await?.1,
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
    assert_eq!(walk_turn(s, chat, prompt, &actions, &[]).await?.1, expected);
    Ok(())
}
