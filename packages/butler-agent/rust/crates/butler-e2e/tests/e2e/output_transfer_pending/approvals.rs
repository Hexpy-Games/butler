use super::*;

#[tokio::test]
async fn clear_closes_a_pending_approval() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CLEAR-APPROVAL")?;
    schema(&setup.sandbox.data, true)?;
    let s = setup.start().await?;
    deletion::seed_authority(&s, "general")?;
    clear(&s, 200).await?;
    let (decision, close_reason): (String, Option<String>) = deletion::authority(&s)?.query_row(
        "SELECT decision, close_reason FROM btcc_authority_requests WHERE request_id='retained'",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    assert_eq!(
        (decision.as_str(), close_reason.as_deref()),
        ("pending", Some("session_archived"))
    );
    s.finish().await
}
