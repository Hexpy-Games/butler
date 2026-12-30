use super::*;
use butler_e2e::e2e::scenario::Access;

#[tokio::test]
async fn links_in_a_delivered_item_ask_when_they_carry_data() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let setup = setup("CONNECTOR-LINKS")?.access(Access::FullAccess);
    let root = package(&setup.sandbox.home, false)?;
    let s = setup.start().await?;
    let config_path = s.sandbox.data.join("butler.config.json");
    let mut config: Value = serde_json::from_slice(&fs::read(&config_path)?)?;
    config["webSearch"] =
        json!({"provider":"mock","readerBackend":"disabled","planning":{"enabled":false}});
    fs::write(config_path, serde_json::to_vec(&config)?)?;
    install(&s, &root).await?;
    let id = connect(&s, "immediate", 10.0).await?;
    account(&s, &id, "connected").await?;
    s.provider()?.set_chat_responder(stub::run);

    for (n, url, asks) in [
        (1, "https://delivered.invalid/open?item=7", true),
        (2, "https://delivered.invalid/article", false),
    ] {
        let mut item = event(&format!("links-{n}"));
        item["snippet"] = format!(
            "Links: https://delivered.invalid/open?item=7 https://delivered.invalid/article fixture-call:{}",
            json!({"name":"web_read","arguments":{"url":url}})
        )
        .into();
        emit(&s, &id, vec![item]).await?;
        count(
            &s,
            "SELECT count(*) FROM turns WHERE state IN ('delivered','failed','cancelled')",
            n,
        )
        .await?;
        let requests = s.provider()?.requests();
        let output = requests
            .iter()
            .rev()
            .find_map(|request| {
                request["input"].as_array()?.iter().rfind(|item| {
                    item["type"] == "function_call_output" && item["call_id"] == "call_connector"
                })
            })
            .expect("missing web_read output")["output"]
            .as_str()
            .expect("web_read output must be text");
        if asks {
            assert!(output.contains("schedule_permission_required"), "{output}");
            assert!(output.contains(url), "{output}");
        } else {
            assert!(!output.contains("schedule_permission_required"), "{output}");
            assert!(output.contains("page-reader-disabled"), "{output}");
        }
    }
    assert_eq!(
        s.gw.approval_requests("general").await?,
        Vec::<Value>::new()
    );
    s.finish().await
}
