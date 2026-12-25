use super::*;

#[tokio::test]
async fn en_01_numbers_are_unique_per_project_and_never_reused() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("EN-01")?.start().await?;
    let first = project(&s).await?;
    let mut creating = tokio::task::JoinSet::new();
    for n in 0..8 {
        let gw = s.gw.clone();
        let path = format!("/projects/{first}/canon/epics");
        creating.spawn(async move { gw.post(&path, json!({"title":format!("과제 {n}")})).await });
    }
    let mut epics = Vec::new();
    while let Some(reply) = creating.join_next().await {
        let reply = reply.map_err(|error| HarnessError(error.to_string()))??;
        epics.push(data(reply, 201));
    }
    epics.sort_by_key(|epic| epic["number"].as_i64());
    let numbers: Vec<_> = epics.iter().map(|epic| epic["number"].as_i64()).collect();
    assert_eq!(numbers, (1..=8).map(Some).collect::<Vec<_>>());
    let board = overview(&s, &first).await?;
    let cards = board["backlog"].as_array().unwrap();
    assert_eq!(cards.len(), 8);
    for epic in &epics {
        let card = cards.iter().find(|card| card["id"] == epic["id"]).unwrap();
        assert_eq!(card["number"], epic["number"]);
    }
    let last = &epics[7];
    let deleted =
        s.gw.send(
            reqwest::Method::DELETE,
            &format!("/canon/epics/{}", last["id"].as_str().unwrap()),
            Some(json!({"expected_revision":last["revision"]}).to_string()),
        )
        .await?;
    data(deleted, 200);
    assert_eq!(create_epic(&s, &first, "다음 과제").await?["number"], 9);
    let second = data(
        s.gw.post(
            "/projects",
            json!({"source":"scratch","display_name":"다른 작업"}),
        )
        .await?,
        201,
    );
    let second = second["project"]["id"].as_str().unwrap();
    assert_eq!(create_epic(&s, second, "첫 과제").await?["number"], 1);
    s.finish().await
}
