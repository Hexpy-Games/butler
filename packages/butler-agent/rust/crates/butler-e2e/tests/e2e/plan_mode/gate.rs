//! What a plan-mode turn refuses, and what still follows the permission level.
use super::*;
use crate::access_tiers::authority::{approve, delivered};
use crate::manage_chats::{ask, stub::result};
use crate::mcp_support::add_server;
use butler_e2e::e2e::{gateway::tool_rows, nonce};

/// Makes one call in `general` and expects the plan-mode refusal, with no card.
async fn refused(s: &Scenario, id: &str, name: &str, arguments: Value) -> Result<(), HarnessError> {
    let turn = ask(s, "general", id, name, arguments).await?;
    assert_eq!(turn_state(&turn), "delivered", "{id}: {turn}");
    assert_refused(s, id).await
}

/// The call `id` was refused and no card waits.
pub(super) async fn assert_refused(s: &Scenario, id: &str) -> Result<(), HarnessError> {
    no_cards(s, "general").await?;
    let output = result(s, id);
    assert_eq!(output["ok"], false, "{id}: {output}");
    assert!(
        output.to_string().contains("plan_mode_no_changes"),
        "{id}: {output}"
    );
    Ok(())
}

fn command(command: &str, state_effect: &str) -> Value {
    json!({"command":command,"summary":"Run it","state_effect":state_effect})
}

async fn session_count(s: &Scenario) -> Result<usize, HarnessError> {
    let reply = s.gw.get("/sessions").await?;
    Ok(reply.data()["sessions"].as_array().expect("sessions").len())
}

/// PLM-03: every kind of change, direct or through `tool_call`, is refused.
#[tokio::test]
async fn plm_03_changes_are_refused_without_a_card() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-03", Access::FullAccess).await?;
    let token = nonce();
    let env = json!({"key":"E2E_MCP_NONCE","source":"literal","value":token});
    add_server(&s, vec![env]).await?;
    let other = new_chat(&s, "Old draft").await?;
    stopped_turn(&s, &other, "Note the plan").await?;
    plan_mode(&s, "general", true).await?;
    let sessions = session_count(&s).await?;
    let path = |name: &str| s.sandbox.workspace.join(name);
    let text = |name: &str| path(name).to_string_lossy().into_owned();

    let write = json!({"path":text("written.txt"),"content":"changed"});
    refused(&s, "write", "write_file", write).await?;
    let touch = command(&format!("touch '{}'", text("touched.txt")), "mutation");
    refused(&s, "command", "run_command", touch).await?;
    let mut background = command(&format!("touch '{}'", text("background.txt")), "read_only");
    background["background"] = true.into();
    refused(&s, "background", "run_command", background).await?;
    let mut waking = command(&format!("touch '{}'", text("waking.txt")), "read_only");
    waking["background"] = true.into();
    waking["wake"] = "output".into();
    refused(&s, "waking", "run_command", waking).await?;
    let steward = json!({"request":"Tidy the notes","safe_title":"Tidy"});
    refused(&s, "delegate", "delegate_to_steward", steward).await?;
    let work = json!({"objective":"Tidy the notes"});
    refused(&s, "work", "start_work", work).await?;
    let schedule =
        json!({"title":"Nightly","prompt":"Tidy the notes","schedule_type":"daily","time":"09:00"});
    refused(&s, "schedule", "create_automation", schedule).await?;
    let mcp = json!({"server_id":"e2e","tool_name":"e2e_echo","arguments":{}});
    refused(&s, "mcp", "call_mcp_tool", mcp).await?;
    // The bridge only calls a catalog tool that this turn has described.
    let describe = json!({"id":"describe-mcp","name":"tool_describe",
        "arguments":{"ids":["mcp:e2e:e2e_echo"]}});
    let bridged = json!({"id":"mcp-bridged","name":"tool_call","first":describe,
        "arguments":{"id":"mcp:e2e:e2e_echo","arguments":{}}});
    let turn = stopped_turn(&s, "general", &format!("fixture-call:{bridged}")).await?;
    assert_eq!(turn_state(&turn), "delivered", "{turn}");
    assert_refused(&s, "mcp-bridged").await?;
    let delete = json!({"action":"delete","session_ids":[other]});
    refused(&s, "delete", "manage_conversation_sessions", delete).await?;
    // The command's arguments arrive one wrapper deep and are repaired by the bridge.
    let wrapped = json!({"id":"native:run_command","arguments":{"input":
        command(&format!("touch '{}'", text("wrapped.txt")), "mutation")}});
    refused(&s, "wrapped", "tool_call", wrapped).await?;

    for file in [
        "written.txt",
        "touched.txt",
        "background.txt",
        "waking.txt",
        "wrapped.txt",
    ] {
        assert!(!path(file).exists(), "{file} was written");
    }
    let view = s.gw.get("/session-view?session_id=general").await?;
    assert_eq!(view.data()["steward_children"], json!([]), "{}", view.text);
    assert_eq!(session_count(&s).await?, sessions);
    let turns = rusqlite::Connection::open(s.sandbox.data.join("agent-runtime/btcc.sqlite"))?;
    let works: i64 = turns.query_row("SELECT count(*) FROM btcc_guided_works", [], |r| r.get(0))?;
    assert_eq!(works, 0);
    let schedules = s.gw.get("/automations").await?;
    assert!(!schedules.text.contains("Nightly"), "{}", schedules.text);
    let requests = s.provider()?.requests();
    assert!(
        !requests
            .iter()
            .any(|body| body.to_string().contains(&token)),
        "the MCP tool ran"
    );
    s.finish().await
}

/// PLM-05: a command labelled as a read runs contained, even under full access.
#[tokio::test]
async fn plm_05_read_only_commands_stay_in_the_sandbox() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-05", Access::FullAccess).await?;
    let seed = s.sandbox.chat_folder("general")?.join("seed.txt");
    std::fs::write(&seed, "seed-marker")?;
    let marker = s.sandbox.chat_folder("general")?.join("marker.txt");
    let sandboxed = s.gw.settings().await?["command_sandbox_reads"] == true;
    plan_mode(&s, "general", true).await?;
    let write = command(
        &format!("printf changed > '{}'", marker.display()),
        "read_only",
    );
    let read = command(&format!("cat '{}'", seed.display()), "read_only");
    if sandboxed {
        for (id, arguments) in [("write", write), ("read", read)] {
            let turn = ask(&s, "general", id, "run_command", arguments).await?;
            assert_eq!(turn_state(&turn), "delivered", "{turn}");
            no_cards(&s, "general").await?;
        }
        let output = result(&s, "read");
        assert!(output.to_string().contains("seed-marker"), "{output}");
    } else {
        refused(&s, "write", "run_command", write).await?;
        refused(&s, "read", "run_command", read).await?;
    }
    assert!(!marker.exists(), "a contained command wrote a file");
    s.finish().await
}

/// PLM-04 and PLM-11: plan mode never allows more than the chat's own level.
#[tokio::test]
async fn plm_04_ask_always_still_asks() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = setup("PLM-04", Access::AskAlways).await?;
    let outside = s.sandbox.home.join("outside.txt");
    std::fs::write(&outside, "outside-marker")?;
    plan_mode(&s, "general", true).await?;
    let read = json!({"requests":[{"path":outside.to_string_lossy()}]});
    let turn = ask(&s, "general", "outside", "read_file", read).await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    assert_eq!(s.gw.approval_requests("general").await?.len(), 1);
    approve(&s, "general", "allow", None).await?;
    delivered(&s, "general", &id_of(&turn)).await?;
    let output = result(&s, "outside");
    assert!(output.to_string().contains("outside-marker"), "{output}");

    let note = s.sandbox.chat_folder("general")?.join("note.txt");
    let write = json!({"id":"accepted-write","name":"write_file",
        "arguments":{"path":note.to_string_lossy(),"content":"written"}});
    let text = format!("Step one: write the note. fixture-call:{write}");
    let proposal = propose(&s, "general", "Write the note", &text).await?;
    let before = turn_ids(&s, "general").await?;
    accept_ok(&s, "general", &proposal).await?;
    let turn = next_turn(&s, "general", &before, STOPPED).await?;
    assert_eq!(turn_state(&turn), "waiting_for_form", "{turn}");
    let cards = s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1, "{cards:?}");
    assert!(!note.exists(), "written before approval");
    approve(&s, "general", "allow", None).await?;
    delivered(&s, "general", &id_of(&turn)).await?;
    assert_eq!(std::fs::read_to_string(&note)?, "written");
    let rows = tool_rows(&s.gw.messages("general").await?, &id_of(&turn));
    assert!(!rows.is_empty(), "the accepted turn has no tool row");
    s.finish().await
}
