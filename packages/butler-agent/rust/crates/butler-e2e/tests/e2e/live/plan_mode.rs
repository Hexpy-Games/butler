//! LIVE-14: in plan mode the live model proposes, and the accepted proposal is
//! carried out.
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use butler_e2e::e2e::gateway::turn_state;
use butler_e2e::e2e::scenario::Scenario;
use butler_e2e::e2e::{HarnessError, live};
use serde_json::json;

use super::{done, eventually, live_turn, start};

/// Relative path to file bytes; a directory has none.
type Tree = BTreeMap<String, Option<Vec<u8>>>;

const FILES: [(&str, &str); 4] = [
    ("2026-09-03.txt", "2026-09-03\n시장에서 사과를 샀다.\n"),
    ("2026-10-14.txt", "2026-10-14\n공원을 한 바퀴 걸었다.\n"),
    ("2026-11-21.txt", "2026-11-21\n저녁에 국을 끓였다.\n"),
    ("2026-12-08.txt", "2026-12-08\n첫눈이 내렸다.\n"),
];

/// Everything under `root`, keyed relative to it.
fn snapshot(root: &Path) -> std::io::Result<Tree> {
    let mut tree = Tree::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let name = path.strip_prefix(root).unwrap().to_string_lossy();
            let name = name.replace('\\', "/");
            if entry.file_type()?.is_dir() {
                tree.insert(name, None);
                pending.push(path);
            } else {
                tree.insert(name, Some(fs::read(&path)?));
            }
        }
    }
    Ok(tree)
}

/// Whether the bytes of every original file are in some file of a subfolder.
fn filed(tree: &Tree) -> bool {
    FILES.iter().all(|(_, text)| {
        tree.iter()
            .any(|(path, bytes)| path.contains('/') && bytes.as_deref() == Some(text.as_bytes()))
    })
}

/// Writes to the public job log, without the sandbox root.
fn log(s: &Scenario, text: &str) {
    let root = s.sandbox.root.display().to_string();
    let text = text
        .replace(&root, "<sandbox>")
        .replace(&root.replace('\\', "/"), "<sandbox>");
    // libtest captures the print macros, not the handle: this shows on a pass too.
    let _ = writeln!(std::io::stderr(), "{text}");
}

/// LIVE-14 — A plan mode proposal is accepted and carried out.
#[tokio::test]
#[ignore = "LIVE tier"]
async fn live_14_plan_mode_proposal_is_accepted_and_carried_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Some((s, _)) = start("LIVE-14").await? else {
        return Ok(());
    };
    let reply =
        s.gw.post("/sessions", json!({"kind": "chat", "title": "memo"}))
            .await?;
    assert_eq!(reply.status, 201, "{}", reply.text);
    let chat = reply.data()["session"]["id"].as_str().unwrap().to_owned();
    let folder = s.sandbox.root.join("notes");
    fs::create_dir(&folder)?;
    for (name, text) in FILES {
        fs::write(folder.join(name), text)?;
    }
    let before = snapshot(&folder)?;
    let controls = format!("/sessions/{chat}/controls");
    let reply = s.gw.patch(&controls, json!({"plan_mode": true})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);

    let request = format!(
        "{} 폴더에 있는 텍스트 파일들을 월별 폴더로 나눠서 정리해 줘.",
        folder.display()
    );
    let (turn_id, turn) = live_turn(&s, &chat, &request).await?;
    let messages = s.gw.messages(&chat).await?;
    let message = messages
        .iter()
        .rfind(|m| m["role"] == "assistant" && m["turn_id"] == turn_id.as_str());
    let proposed = message.is_some_and(|m| !m["plan_proposal"].is_null());
    let text = message.and_then(|m| m["text"].as_str()).unwrap_or("");
    let status = format!("turn {} plan_proposal={proposed}", turn_state(&turn));
    live::report("LIVE-14", &status);
    log(&s, text);
    assert_eq!(turn_state(&turn), "delivered");
    let message = message.expect("no reply");
    assert_eq!(message["plan_proposal"]["status"], "pending", "not pending");
    assert!(!text.trim().is_empty(), "blank reply");
    assert_eq!(snapshot(&folder)?, before, "changed before the accept");

    live::spend_turn()?;
    let id = message["id"].as_str().unwrap();
    let accept = format!("/sessions/{chat}/plan-proposals/{id}/accept");
    let reply = s.gw.post(&accept, json!({})).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    let reply = s.gw.get(&controls).await?;
    assert_eq!(
        reply.data()["controls"]["plan_mode"],
        false,
        "{}",
        reply.text
    );
    // A delegated helper may do the work after the accepted turn ends.
    eventually("every file is in a subfolder", || async {
        // An entry may vanish or be locked while it is moved.
        Ok(snapshot(&folder).is_ok_and(|now| now != before && filed(&now)))
    })
    .await?;
    let paths = snapshot(&folder).map(|tree| tree.into_keys().collect::<Vec<_>>());
    log(&s, &format!("after: {paths:?}"));
    s.finish().await?;
    done("LIVE-14")
}
