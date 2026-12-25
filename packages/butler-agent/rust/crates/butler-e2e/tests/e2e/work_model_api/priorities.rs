use super::*;

#[tokio::test]
async fn ep_levels_belong_to_one_project_and_clear_when_removed() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("EP-levels")?.start().await?;
    let first = project(&s).await?;
    let path = format!("/projects/{first}/canon/priorities");
    let defaults = json!([
        {"level":0,"name":""},{"level":1,"name":""},{"level":2,"name":""},{"level":3,"name":""}
    ]);
    let initial = data(s.gw.get(&path).await?, 200);
    assert_eq!(initial["levels"], defaults);
    assert_eq!(initial["revision"], 0);
    let ranked = data(
        s.gw.post(
            &format!("/projects/{first}/canon/epics"),
            json!({"title":"급한 과제","priority":1}),
        )
        .await?,
        201,
    );
    let plain = create_epic(&s, &first, "보통 과제").await?;
    assert_eq!(ranked["priority"], 1);
    assert_eq!(plain.get("priority"), Some(&Value::Null));
    let board = overview(&s, &first).await?;
    for epic in [&ranked, &plain] {
        let card = board["backlog"]
            .as_array()
            .unwrap()
            .iter()
            .find(|card| card["id"] == epic["id"])
            .unwrap();
        assert_eq!(card["priority"], epic["priority"]);
    }
    let plain_path = format!("/canon/epics/{}", plain["id"].as_str().unwrap());
    let mut current = plain.clone();
    for priority in [json!(2), Value::Null] {
        current = data(
            s.gw.patch(
                &plain_path,
                json!({"expected_revision":current["revision"],"priority":priority}),
            )
            .await?,
            200,
        );
        assert_eq!(current["priority"], priority);
    }
    let rejected =
        s.gw.patch(
            &plain_path,
            json!({"expected_revision":current["revision"],"priority":7}),
        )
        .await?;
    assert_eq!(rejected.status, 400, "{}", rejected.text);
    assert!(
        rejected.text.contains("P0, P1, P2, P3"),
        "{}",
        rejected.text
    );
    let stream = LiveEvents::subscribe(&s.gw, 0).await?;
    let change = json!({"expected_revision":0,"levels":[
        {"level":4,"name":""},{"level":0,"name":"긴급"},{"level":3,"name":""},{"level":2,"name":""}
    ]});
    let saved = data(s.gw.patch(&path, change.clone()).await?, 200);
    assert_eq!(saved["revision"], 1);
    assert_eq!(
        saved["levels"],
        json!([
            {"level":0,"name":"긴급"},{"level":2,"name":""},{"level":3,"name":""},{"level":4,"name":""}
        ])
    );
    let ranked_path = format!("/canon/epics/{}", ranked["id"].as_str().unwrap());
    let cleared = data(s.gw.get(&ranked_path).await?, 200);
    assert_eq!(cleared.get("priority"), Some(&Value::Null));
    assert_eq!(cleared["revision"], ranked["revision"]);
    for (kind, id) in [("work", &ranked["id"]), ("priority", &json!(first))] {
        stream
            .wait_for(Duration::from_secs(10), |e| {
                e["type"] == "canon.changed"
                    && e["payload"]["kind"] == kind
                    && e["payload"]["id"] == *id
            })
            .await?;
    }
    assert_eq!(s.gw.patch(&path, change).await?.status, 409);
    let eleven: Vec<_> = (0..11).map(|n| json!({"level":n,"name":""})).collect();
    for levels in [
        json!([{"level":0,"name":""},{"level":0,"name":""}]),
        json!(eleven),
        json!([]),
        json!([{"level":0,"name":"가".repeat(33)}]),
    ] {
        let reply =
            s.gw.patch(&path, json!({"expected_revision":1,"levels":levels}))
                .await?;
        assert_eq!(reply.status, 400, "{}", reply.text);
    }
    let second = project(&s).await?;
    let other = data(
        s.gw.get(&format!("/projects/{second}/canon/priorities"))
            .await?,
        200,
    );
    assert_eq!(other["levels"], defaults);
    let ranked_again = data(
        s.gw.patch(
            &ranked_path,
            json!({"expected_revision":cleared["revision"],"priority":4}),
        )
        .await?,
        200,
    );
    s.restart().await?;
    assert_eq!(data(s.gw.get(&path).await?, 200), saved);
    for (epic_path, priority) in [(&ranked_path, &ranked_again), (&plain_path, &current)] {
        let epic = data(s.gw.get(epic_path).await?, 200);
        assert_eq!(epic["priority"], priority["priority"]);
    }
    s.finish().await
}
