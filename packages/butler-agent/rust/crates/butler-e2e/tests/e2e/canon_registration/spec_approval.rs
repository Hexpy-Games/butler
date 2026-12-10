use super::*;

#[tokio::test]
async fn cp_spec_criterion_removal_stays_a_draft_in_auto() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let (s, script, server, project, chat) = setup("CP-SPEC-APPROVAL", Access::Auto).await?;
    let epic = data(
        s.gw.post(
            &format!("/projects/{project}/canon/epics"),
            json!({"title":"Export"}),
        )
        .await?,
        201,
    );
    let body = "# Export design\n- EX-01 Open CSV\n- EX-02 Export rows";
    run(
        &s, &script, &chat, "명세를 등록해 줘",
        vec![("canon_propose", json!({"project_id":project,"summary":"Create export spec","changes":[{"op":"spec.create","id":epic["id"],"body":body}]}))],
    ).await?;
    assert_eq!(asks(&s, &chat).await?["open_count"], 0);
    let detail = data(
        s.gw.get(&format!("/canon/epics/{}", epic["id"].as_str().unwrap()))
            .await?,
        200,
    );
    let spec = &detail["specs"][0];
    let path = format!("/canon/specs/{}", spec["node_id"].as_str().unwrap());
    draft(&s, &script, &chat, json!({"project_id":project,"summary":"Remove export criterion","changes":[{"op":"spec.edit","id":spec["node_id"],"expected_revision":spec["revision"],"body":"# Export design\n- EX-01 Open CSV"}]})).await?;
    assert_eq!(data(s.gw.get(&path).await?, 200)["body"], body);
    server.abort();
    s.finish().await
}
