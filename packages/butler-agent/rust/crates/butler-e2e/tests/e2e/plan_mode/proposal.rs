//! How a proposal is stored, sent to the model and accepted.
use super::*;
use crate::manage_chats::stub::result;
use butler_e2e::e2e::chatgpt_wire;
use std::{collections::BTreeMap, path::Path};

const PLAN_TEXT: &str =
    "Found: two notes.\n\n1. Merge them.\n2. Remove the old one.\n\nRisk: none.";

/// The Project Ledger and Canon files of the data folder.
fn records(data: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    fn walk(folder: &Path, out: &mut BTreeMap<std::path::PathBuf, Vec<u8>>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.insert(path.clone(), std::fs::read(&path).unwrap_or_default());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(&data.join("project-ledger"), &mut out);
    walk(&data.join("canon"), &mut out);
    out
}

/// The text of every input item of a request.
fn input_text(body: &Value) -> String {
    body["input"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| item["content"][0]["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// PLM-07, PLM-10 and PLM-12: stored whole from one round, accepted once.
#[tokio::test]
async fn plm_07_proposal_is_stored_whole_and_accepted_once() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-07", Access::FullAccess).await?;
    plan_mode(&s, "general", true).await?;
    let before_records = records(&s.sandbox.data);
    let spec = json!({"title":"Tidy the notes","text":PLAN_TEXT,"one_round":true});
    let proposal = planned(&s, "general", spec).await?;
    assert_eq!(proposal["text"], PLAN_TEXT, "{proposal}");
    assert_eq!(
        proposal["plan_proposal"],
        json!({"title":"Tidy the notes","status":"pending"}),
        "{proposal}"
    );
    assert_eq!(records(&s.sandbox.data), before_records);

    let before = turn_ids(&s, "general").await?;
    let start = s.provider()?.request_count();
    let accepted = accept_ok(&s, "general", &proposal).await?;
    assert_eq!(
        accepted["message"]["plan_proposal"]["status"], "accepted",
        "{accepted}"
    );
    assert_eq!(
        accepted["controls"]["controls"]["plan_mode"], false,
        "{accepted}"
    );
    let turn = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_eq!(turn["execution_controls"]["plan_mode"], false, "{turn}");
    let requests = requests_since(&s, start)?;
    assert_eq!(requests.len(), 1, "{requests:?}");
    let input = input_text(&requests[0]);
    assert_eq!(
        stub::accepted_in(&input),
        Some(json!({"title":"Tidy the notes","text":PLAN_TEXT})),
        "{input}"
    );

    let counts = (turn_ids(&s, "general").await?, queue_rows(&s, "general")?);
    accept_ok(&s, "general", &proposal).await?;
    assert_eq!(
        (turn_ids(&s, "general").await?, queue_rows(&s, "general")?),
        counts,
        "a second accept started something"
    );

    let start = s.provider()?.request_count();
    let next = stopped_turn(&s, "general", "And now?").await?;
    assert_eq!(turn_state(&next), "delivered", "{next}");
    assert_eq!(next["execution_controls"]["plan_mode"], false, "{next}");
    let requests = requests_since(&s, start)?;
    assert_ne!(requests.len(), 0, "no request");
    for body in &requests {
        assert!(!input_text(body).contains(ACCEPTED_HEADING), "{body}");
    }
    s.finish().await
}

/// PLM-07: the proposal survives a tool call beside it or after it.
#[tokio::test]
async fn plm_07_proposal_text_survives_other_tool_calls() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-07-TOOLS", Access::FullAccess).await?;
    plan_mode(&s, "general", true).await?;
    let mark = |id: &str| json!({"id":id,"name":"propose_plan","arguments":{"title":"Tidy"}});
    let read = |id: &str| json!({"id":id,"name":"read_file","arguments":{"requests":[{"path":"notes.md"}]}});
    let remark = "Let me check one more file.";
    let beside = json!([
        {"say":PLAN_TEXT,"calls":[mark("mark-beside"),read("read-beside")]},
        {"say":"That is the plan."},
    ]);
    let after = json!([
        {"say":PLAN_TEXT,"calls":[mark("mark-after")]},
        {"say":remark,"calls":[read("read-after")]},
        {"say":"That is all."},
    ]);
    for rounds in [beside, after] {
        let reply = planned(&s, "general", json!({"rounds":rounds})).await?;
        let text = reply["text"].as_str().unwrap_or_default();
        assert!(text.contains(PLAN_TEXT), "{reply}");
        assert!(!text.contains(remark), "{reply}");
        assert_eq!(reply["plan_proposal"]["status"], "pending", "{reply}");
    }
    s.finish().await
}

/// PLM-07: a plan-mode reply shows no answer cards.
#[tokio::test]
async fn plm_07_answer_blocks_are_refused_in_plan_mode() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-07-BLOCKS", Access::FullAccess).await?;
    plan_mode(&s, "general", true).await?;
    let blocks = json!({"id":"blocks","name":"answer_blocks","arguments":{"blocks":[
        {"type":"table","columns":["Note"],"rows":[["One"]]}]}});
    let rounds = json!([{"calls":[blocks]},{"say":PLAN_TEXT}]);
    let reply = planned(&s, "general", json!({"rounds":rounds})).await?;
    assert!(reply["answer_blocks"].is_null(), "{reply}");
    let output = result(&s, "blocks");
    assert_eq!(output["ok"], false, "{output}");
    assert!(
        output.to_string().contains("plan_mode_text_only"),
        "{output}"
    );
    s.finish().await
}

/// PLM-09: the mode changes neither the instructions nor the tool list.
#[tokio::test]
async fn plm_09_prompt_prefix_is_the_same_with_the_mode_on_and_off() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-09", Access::FullAccess).await?;
    let mut prefixes = Vec::new();
    for on in [false, true, false] {
        plan_mode(&s, "general", on).await?;
        let start = s.provider()?.request_count();
        let turn = stopped_turn(&s, "general", "What is in the notes?").await?;
        assert_eq!(turn_state(&turn), "delivered", "{turn}");
        assert_eq!(turn["execution_controls"]["plan_mode"], on, "{turn}");
        let request = requests_since(&s, start)?.remove(0);
        assert_eq!(input_text(&request).contains("## Plan mode\n"), on);
        let tools = chatgpt_wire::tools(&request).collect::<Vec<_>>();
        assert!(!tools.is_empty(), "{request}");
        prefixes.push((
            serde_json::to_vec(&request["instructions"])?,
            serde_json::to_vec(&tools)?,
        ));
    }
    for prefix in &prefixes[1..] {
        assert!(prefix.0 == prefixes[0].0, "instructions differ");
        assert!(prefix.1 == prefixes[0].1, "tools differ");
    }
    s.finish().await
}
