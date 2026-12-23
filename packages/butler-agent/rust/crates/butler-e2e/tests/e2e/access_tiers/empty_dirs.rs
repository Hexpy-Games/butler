//! LF-01: list_files names an empty subfolder, so the answer can name it.
use super::stub::{self, call};
use super::{delivered, outputs};
use butler_e2e::e2e::{HarnessError, cassette::Cassette, scenario::Setup};
use serde_json::json;

#[tokio::test]
async fn list_files_names_empty_subfolders() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (url, script, server) = stub::start().await?;
    let setup = Setup::new("LIST-EMPTY-DIRS")?
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"));
    let folder = setup.sandbox.chat_folder("general")?.join("box");
    std::fs::create_dir_all(folder.join("full"))?;
    std::fs::create_dir_all(folder.join("empty"))?;
    std::fs::write(folder.join("full/a.txt"), "a")?;
    let prompt = "What is in the box folder?";
    script.rounds.lock().unwrap().insert(prompt.into(), vec![
        call("list-box", "list_files", &json!({"root": folder.to_string_lossy()})),
        json!({"type":"message","id":"msg_box","role":"assistant","status":"completed",
            "content":[{"type":"output_text","text":"The box folder has full/a.txt and an empty subfolder named empty.","annotations":[]}]}),
    ]);
    let s = setup.start().await?;
    let turn = s.gw.say_turn("general", prompt).await?;
    delivered(&s, "general", &turn).await?;
    let output = outputs(&s, "general", &turn, &script, prompt)
        .await?
        .join("\n");
    assert!(output.contains("box/empty"), "{output}");
    // the delivered answer
    let messages = s.gw.messages("general").await?;
    let answer = messages
        .iter()
        .find(|m| m["turn_id"] == turn.as_str() && m["role"] == "assistant")
        .and_then(|m| m["text"].as_str())
        .unwrap_or_default()
        .to_owned();
    assert!(answer.contains("empty subfolder named empty"), "{answer}");
    server.abort();
    s.finish().await
}
