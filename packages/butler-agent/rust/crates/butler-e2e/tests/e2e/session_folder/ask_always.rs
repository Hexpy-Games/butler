//! FOLDER-02A (모두 확인): a subfolder switch asks.

use super::{
    Access, HarnessError, approve, binding, call, canonical, json, project, settle, turn_state,
    wait_delivered,
};

#[tokio::test]
async fn ask_always_asks_before_a_subfolder_switch() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, chat, project, script, server) = project(Access::AskAlways, "FOLDER-02A").await?;
    const SUB: &str = "Work in the sub folder.";
    script.set(
        SUB,
        vec![call(
            "switch",
            "switch_folder",
            &json!({"path":"sub","reason":"Focus on sub"}),
        )],
    );
    let (id, turn) = settle(&s, &chat, SUB).await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    assert_ne!(
        binding(&s)?.0,
        canonical(&project.join("sub")).to_string_lossy(),
        "moved before approval"
    );
    let cards = approve(&s, &chat).await?;
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0]["approval"]["action_kind"], "switch_folder");
    wait_delivered(&s, &chat, &id).await?;
    assert_eq!(
        binding(&s)?.0,
        canonical(&project.join("sub")).to_string_lossy()
    );
    s.finish().await?;
    server.abort();
    Ok(())
}
