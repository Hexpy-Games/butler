//! What a plan's steps read outside keeps the origin of the run: the user's stays whole, any other is left out.
use super::run_note::requests;
use super::unfinished::wait_card;
use super::*;
use crate::butler_step::{memory_text, step};
use crate::canon_link::stub::Script;
use butler_e2e::e2e::{gateway::turn_state, scenario::Scenario};
use serde_json::Value;
use std::sync::{Arc, atomic::Ordering};
use std::time::Duration;

const RUN: &str = "Run this plan";

struct Run {
    s: Scenario,
    script: Arc<Script>,
    server: tokio::task::JoinHandle<()>,
    epics: Vec<String>,
    chat: String,
}

/// A plan whose every step reads outside text and reports it.
async fn begin(name: &str) -> Result<Run, HarnessError> {
    let (s, script, server, first, chat) = crate::canon_link::setup(name, false, false).await?;
    let access =
        s.gw.patch(
            &format!("/sessions/{chat}/controls"),
            json!({"access_mode":"full_access"}),
        )
        .await?;
    assert_eq!(access.status, 200, "{}", access.text);
    let (plan, epics) = plan(&s, &script, &first).await?;
    script.reads_outside.store(true, Ordering::SeqCst);
    *script.queue_request.lock().unwrap() = Some(json!({"op":"plan_run","plan_id":plan}));
    Ok(Run {
        s,
        script,
        server,
        epics,
        chat,
    })
}

/// Whether memory and a later turn hold what the steps of `epics` read; nothing asked.
async fn told(run: &Run, epics: &[String], kept: bool) -> Result<(), HarnessError> {
    let from = requests(&run.script).len();
    run.s.turn(&run.chat, "What does this mean?").await?;
    let later = requests(&run.script)[from..].concat();
    let memory = memory_text(&run.s);
    for epic in epics {
        let said = format!("PLANTED-{epic}");
        assert_eq!(later.contains(&said), kept, "{later}");
        assert_eq!(memory.contains(&said), kept, "{memory}");
    }
    let cards = run.s.gw.approval_requests(&run.chat).await?;
    assert_eq!(cards, Vec::<Value>::new());
    Ok(())
}

/// The second step's first request: once it reads outside text itself, it may see what others read.
fn second_step(run: &Run) -> String {
    let begins = format!("This Turn processes canon:epic/{}", run.epics[1]);
    requests(&run.script)
        .into_iter()
        .find(|body| body.contains(&begins))
        .expect("the second step")
}

/// The run ends; `kept` says whether the second step got the first one's text, too.
async fn ends(run: Run, kept: bool) -> Result<(), HarnessError> {
    wait_done(&run.s, &run.chat, 3).await?;
    let second = second_step(&run);
    let first = format!("PLANTED-{}", run.epics[0]);
    assert_eq!(second.contains(&first), kept, "{second}");
    told(&run, &run.epics, kept).await?;
    run.s.finish().await?;
    run.server.abort();
    Ok(())
}

#[tokio::test]
async fn the_users_plan_hands_each_result_to_the_next_step() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = begin("CB-ORIGIN-USER").await?;
    run.script.release();
    run.s.turn(&run.chat, RUN).await?;
    ends(run, true).await
}

#[tokio::test]
async fn a_plan_butler_started_leaves_its_results_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = begin("CB-ORIGIN-BUTLER").await?;
    run.script.release();
    step(&run.s, &run.chat, RUN, false).await?;
    ends(run, false).await
}

/// The step's Steward closes with what its Worker read.
#[tokio::test]
async fn a_delegated_steps_result_reaches_the_next_step_only_in_the_users_run()
-> Result<(), HarnessError> {
    butler_e2e::gate!();
    for user in [false, true] {
        let run = begin(&format!("CB-ORIGIN-DELEGATED-{user}")).await?;
        run.script.delegate.store(true, Ordering::SeqCst);
        run.script.release();
        if user {
            run.s.turn(&run.chat, RUN).await?;
        } else {
            step(&run.s, &run.chat, RUN, false).await?;
        }
        wait_done(&run.s, &run.chat, 3).await?;
        let second = second_step(&run);
        let first = format!("PLANTED-{}", run.epics[0]);
        assert_eq!(second.contains(&first), user, "{second}");
        run.s.finish().await?;
        run.server.abort();
    }
    Ok(())
}

/// The user's first step was left open; Butler's own turn finishes it, and the run goes on.
#[tokio::test]
async fn a_plan_butler_let_go_on_leaves_its_results_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = begin("CB-ORIGIN-RESUMED").await?;
    let first = run.epics[0].clone();
    run.script.quick_epics.lock().unwrap().push(first.clone());
    run.script.release();
    run.s.turn(&run.chat, RUN).await?;
    wait_card(&run.s, "pending").await?;
    run.script.quick_epics.lock().unwrap().clear();
    let close = format!("Process canon:epic/{first} now");
    step(&run.s, &run.chat, &close, false).await?;
    wait_done(&run.s, &run.chat, 3).await?;
    told(&run, &run.epics, false).await?;
    run.s.finish().await?;
    run.server.abort();
    Ok(())
}

/// The user stopped the run; Butler's own turn starts one of its waiting steps.
#[tokio::test]
async fn a_step_butler_started_after_a_stop_leaves_its_result_out() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let run = begin("CB-ORIGIN-RESTARTED").await?;
    run.s.turn(&run.chat, RUN).await?;
    run.script.wait_held().await;
    stop(&run).await?;
    run.script.release();
    // A stop holds everything Butler would post until the user writes again.
    run.s.turn(&run.chat, "What does this mean?").await?;
    let second = [run.epics[1].clone()];
    *run.script.queue_request.lock().unwrap() = Some(json!({"op":"start_now","epic_id":second[0]}));
    step(&run.s, &run.chat, "Queue this epic", false).await?;
    wait_done(&run.s, &run.chat, 1).await?;
    told(&run, &second, false).await?;
    run.s.finish().await?;
    run.server.abort();
    Ok(())
}

async fn stop(run: &Run) -> Result<(), HarnessError> {
    let turns = run.s.gw.turns(&run.chat).await?;
    let running = turns
        .iter()
        .find(|turn| turn_state(turn) != "delivered")
        .expect("the running step")["id"]
        .as_str()
        .unwrap();
    let path = format!("/turns/{running}/cancel");
    let stopped = run.s.gw.post(&path, json!({})).await?;
    assert_eq!(stopped.status, 202, "{}", stopped.text);
    run.s
        .gw
        .wait_terminal(&run.chat, running, Duration::from_secs(30))
        .await?;
    Ok(())
}
