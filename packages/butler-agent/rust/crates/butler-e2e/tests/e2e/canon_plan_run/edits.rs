use super::*;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};
#[tokio::test]
async fn queue_edits_cas_and_running_pin() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) = crate::canon_link::setup("CB-CAS", false, false).await?;
    let (plan, epics) = plan(&s, &script, &first).await?;
    script.quick.store(true, Ordering::SeqCst);
    let view = data(
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"plan_run","plan_id":plan}),
        )
        .await?,
        200,
    );
    let path = format!("/sessions/{chat}/canon/queue/edits");
    let conflict =
        s.gw.post(
            &path,
            json!({"expected_graph_revision":0,"op":"delete","epic_id":epics[2]}),
        )
        .await?;
    assert_eq!(conflict.status, 409, "{}", conflict.text);
    assert_eq!(conflict.body["graph_revision"], view["graph_revision"]);
    data(s.gw.post(&path,json!({"expected_graph_revision":view["graph_revision"],"op":"join_stack","epic_id":epics[2],"target_epic_id":epics[1]})).await?,200);
    let view = data(
        s.gw.get(&format!("/sessions/{chat}/canon/queue")).await?,
        200,
    );
    assert_eq!(
        view["chains"][0]["steps"][1]["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // The first epic is pinned once its step Turn has started; before that it may still be deleted.
    let deadline = Instant::now() + Duration::from_secs(30);
    let view = loop {
        let view = data(
            s.gw.get(&format!("/sessions/{chat}/canon/queue")).await?,
            200,
        );
        let started = view["chains"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|chain| chain["steps"].as_array().unwrap())
            .flat_map(|step| step["items"].as_array().unwrap())
            .any(|item| {
                item["epic_id"] == first.as_str()
                    && item["state"] == "running"
                    && item["waiting_to_start"].is_null()
            });
        if started {
            break view;
        }
        assert!(
            Instant::now() < deadline,
            "first epic did not start: {view}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let pinned =
        s.gw.post(
            &path,
            json!({"expected_graph_revision":view["graph_revision"],"op":"delete","epic_id":first}),
        )
        .await?;
    assert_eq!(pinned.status, 400, "{}", pinned.text);
    s.finish().await?;
    server.abort();
    Ok(())
}
#[tokio::test]
async fn cn_20_queue_delete_keeps_the_epic_in_its_plan() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, first, chat) = crate::canon_link::setup("CN-20", false, false).await?;
    let (plan, epics) = plan(&s, &script, &first).await?;
    script.quick.store(true, Ordering::SeqCst);
    let view = data(
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue"),
            json!({"op":"plan_run","plan_id":plan}),
        )
        .await?,
        200,
    );
    let before = data(s.gw.get(&format!("/canon/epics/{}", epics[2])).await?, 200);
    data(
        s.gw.post(
            &format!("/sessions/{chat}/canon/queue/edits"),
            json!({"expected_graph_revision":view["graph_revision"],"op":"delete","epic_id":epics[2]}),
        )
        .await?,
        200,
    );
    let view = data(
        s.gw.get(&format!("/sessions/{chat}/canon/queue")).await?,
        200,
    );
    assert!(!view.to_string().contains(&epics[2]), "{view}");
    let after = data(s.gw.get(&format!("/canon/epics/{}", epics[2])).await?, 200);
    assert_eq!(after["plan_id"], plan);
    assert_eq!(after["canon_status"], before["canon_status"]);
    assert_eq!(after["title"], before["title"]);
    let overview = data(s.gw.get(&format!("/canon/plans/{plan}")).await?, 200);
    let works: Vec<_> = overview["works"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(works, epics);
    s.finish().await?;
    server.abort();
    Ok(())
}
