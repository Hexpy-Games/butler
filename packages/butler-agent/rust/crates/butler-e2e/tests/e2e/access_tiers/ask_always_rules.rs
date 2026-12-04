use super::stub::{self, call};
use super::{approve, assert_counts, delivered, outputs, paused};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Setup},
};
use serde_json::json;

#[tokio::test]
async fn ask_always_asks_until_a_chat_folder_rule() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("APPROVAL-ASK-ALWAYS")?
        .access(Access::AskAlways)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let work = setup.sandbox.home.join("work");
    std::fs::create_dir(&work)?;
    std::fs::write(work.join("a.txt"), "ask-always-marker")?;
    let s = setup.start().await?;
    let chat = "general";
    let read = call(
        "cat",
        "run_command",
        &json!({"command":"cat ~/work/a.txt","cwd":"~/work","summary":"Read file","state_effect":"read_only"}),
    );

    let prompt = "Read before the rule.";
    script
        .rounds
        .lock()
        .unwrap()
        .insert(prompt.into(), vec![read.clone()]);
    let turn = paused(&s, chat, prompt).await?;
    approve(&s, chat, "deny", None).await?;
    delivered(&s, chat, &turn).await?;

    let prompt = "Add the folder rule.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![call(
            "rule",
            "propose_permission_rule",
            &json!({"effect":"allow","kind":"folder","pattern":"~/work","scope":"always","reason":"Work in ~/work without asking"}),
        )],
    );
    let turn = paused(&s, chat, prompt).await?;
    approve(&s, chat, "allow", None).await?;
    delivered(&s, chat, &turn).await?;
    let listed = s.gw.get("/allowed-folders").await?;
    assert_eq!(listed.data()["folders"].as_array().unwrap().len(), 1);

    let prompt = "Read after the rule.";
    script
        .rounds
        .lock()
        .unwrap()
        .insert(prompt.into(), vec![read]);
    let turn = s.gw.say_turn(chat, prompt).await?;
    delivered(&s, chat, &turn).await?;
    assert_counts(&s, &turn, 0, 0)?;
    assert!(
        outputs(&s, chat, &turn, &script, prompt)
            .await?
            .iter()
            .any(|output| output.contains("ask-always-marker"))
    );

    let prompt = "Read from the chat folder.";
    script.rounds.lock().unwrap().insert(
        prompt.into(),
        vec![call(
            "cat-here",
            "run_command",
            &json!({"command":"cat ~/work/a.txt","cwd":".","summary":"Read file","state_effect":"read_only"}),
        )],
    );
    let turn = paused(&s, chat, prompt).await?;
    approve(&s, chat, "deny", None).await?;
    delivered(&s, chat, &turn).await?;
    s.finish().await?;
    server.abort();
    Ok(())
}
