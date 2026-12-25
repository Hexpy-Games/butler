//! "Allow in this chat" answers the next identical request of the same chat.
use super::stub::{self, Script, call};
use super::{approve, assert_counts, delivered, outputs, paused};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Access, Scenario, Setup},
};
use butler_platform::command_sandbox;
use serde_json::{Value, json};
use std::sync::Arc;

const CHAT: &str = "general";

async fn start(
    name: &str,
) -> Result<(Scenario, Arc<Script>, tokio::task::JoinHandle<()>), HarnessError> {
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new(name)?
        .access(Access::Auto)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    std::fs::create_dir(setup.sandbox.home.join("outside"))?;
    Ok((setup.start().await?, script, server))
}

fn rounds(script: &Script, prompt: &str, steps: Vec<Value>) {
    script.rounds.lock().unwrap().insert(prompt.into(), steps);
}

/// Allows the one card of `prompt` for the chat and returns its operation.
async fn allow_in_chat(s: &Scenario, prompt: &str) -> Result<Value, HarnessError> {
    let turn = paused(s, CHAT, prompt).await?;
    let cards = s.gw.approval_requests(CHAT).await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    let operation = cards[0]["approval"]["operation"].clone();
    assert_ne!(operation["allow_conversation"], false, "{operation}");
    approve(s, CHAT, "allow", Some("conversation")).await?;
    delivered(s, CHAT, &turn).await?;
    Ok(operation)
}

async fn runs_without_a_card(s: &Scenario, prompt: &str) -> Result<String, HarnessError> {
    let turn = s.gw.say_turn(CHAT, prompt).await?;
    delivered(s, CHAT, &turn).await?;
    assert_counts(s, &turn, 0, 0)?;
    Ok(turn)
}

async fn asks_and_is_denied(s: &Scenario, prompt: &str) -> Result<(), HarnessError> {
    let turn = paused(s, CHAT, prompt).await?;
    approve(s, CHAT, "deny", None).await?;
    delivered(s, CHAT, &turn).await
}

#[tokio::test]
async fn schedule_without_an_id_is_covered_by_its_chat_permission() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server) = start("REPEAT-SCHEDULE").await?;
    let create = |title: &str| {
        vec![
            call(
                "describe",
                "tool_describe",
                &json!({"ids":["native:create_automation"]}),
            ),
            call(
                "create",
                "tool_call",
                &json!({"id":"native:create_automation","arguments":{"title":title,
                    "prompt":"Summarize the day.","schedule_type":"interval",
                    "interval_minutes":60}}),
            ),
        ]
    };
    rounds(&script, "Create it.", create("Summary"));
    rounds(&script, "Create it again.", create("Summary"));
    rounds(&script, "Create another.", create("Another summary"));

    allow_in_chat(&s, "Create it.").await?;
    runs_without_a_card(&s, "Create it again.").await?;
    asks_and_is_denied(&s, "Create another.").await?;

    let listed = s.gw.get("/automations").await?;
    let created = listed.data()["automations"].as_array().unwrap().clone();
    assert_eq!(created.len(), 2, "{created:?}");
    assert!(created.iter().all(|row| row["title"] == "Summary"));
    s.finish().await?;
    server.abort();
    Ok(())
}

fn run(text: &str, effect: &str) -> Vec<Value> {
    vec![call(
        &format!("{text}-{effect}-{}", uuid::Uuid::new_v4()),
        "run_command",
        &json!({"command":format!("echo {text}-{effect}"),"cwd":"~/outside",
            "sandbox":"none","state_effect":effect,"summary":"Print text"}),
    )]
}

#[tokio::test]
async fn uncontained_command_outside_is_covered_by_its_chat_permission() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let (s, script, server) = start("REPEAT-OUTSIDE-COMMAND").await?;
    for effect in ["mutation", "read_only"] {
        let [first, again, other] =
            ["Run", "Repeat", "Change"].map(|verb| format!("{verb} the {effect} command."));
        rounds(&script, &first, run("same", effect));
        rounds(&script, &again, run("same", effect));
        rounds(&script, &other, run("other", effect));

        let operation = allow_in_chat(&s, &first).await?;
        // A prefix rule never covers this folder, so the card offers none.
        assert!(operation.get("rule_prefixes").is_none(), "{operation}");
        let turn = runs_without_a_card(&s, &again).await?;
        let output = outputs(&s, CHAT, &turn, &script, &again).await?;
        assert!(
            output
                .iter()
                .any(|raw| raw.contains(&format!("same-{effect}"))),
            "{output:?}"
        );
        asks_and_is_denied(&s, &other).await?;
    }
    // Its output is outside content: the saved permission then answers no
    // further uncontained command in the turn.
    for effect in ["mutation", "read_only"] {
        let prompt = format!("Run the {effect} command after outside content.");
        let steps = [run("same", "read_only"), run("same", effect)].concat();
        rounds(&script, &prompt, steps);
        let turn = paused(&s, CHAT, &prompt).await?;
        assert_counts(&s, &turn, 1, 1)?;
        let cards = s.gw.approval_requests(CHAT).await?;
        assert_eq!(cards[0]["reason"], "authority.taintReason", "{cards:?}");
        approve(&s, CHAT, "deny", None).await?;
        delivered(&s, CHAT, &turn).await?;
    }
    if command_sandbox::folder_write_available() {
        // The same command contained still needs its folder's own grant.
        let prompt = "Run the command contained.";
        let contained = call(
            "contained",
            "run_command",
            &json!({"command":"echo same-mutation","cwd":"~/outside",
                "state_effect":"mutation","summary":"Print text"}),
        );
        rounds(&script, prompt, vec![contained]);
        let turn = paused(&s, CHAT, prompt).await?;
        let cards = s.gw.approval_requests(CHAT).await?;
        assert!(
            cards[0]["approval"]["operation"]["command_folders"].is_array(),
            "{cards:?}"
        );
        approve(&s, CHAT, "deny", None).await?;
        delivered(&s, CHAT, &turn).await?;
    }
    s.finish().await?;
    server.abort();
    Ok(())
}
