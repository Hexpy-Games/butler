use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
#[tokio::test]
async fn auto_and_full_access_generate_losslessly_and_record_cost() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for access in [Access::Auto, Access::FullAccess] {
        let f = Fixture::start(access, "openai").await?;
        f.script("Make a picture", vec![generate("gen")]);
        f.run("Make a picture").await?;
        assert!(
            f.script
                .requests
                .lock()
                .unwrap()
                .iter()
                .flat_map(|request| request["input"].as_array().into_iter().flatten())
                .any(|item| {
                    item["type"] == "function_call_output"
                        && item["call_id"] == "gen"
                        && item["output"].as_array().is_some_and(|parts| {
                            parts.iter().any(|part| {
                                part["type"] == "input_image"
                                    && part["image_url"].as_str().is_some_and(|url| {
                                        url.starts_with("data:image/jpeg;base64,")
                                    })
                            })
                        })
                }),
            "the follow-up model request must receive the generated JPEG"
        );
        let output = f.output("gen");
        assert_eq!(output["schema"], "butler.image.v1", "{output}");
        assert_eq!(output["status"], "ok");
        assert!(output["parent"].is_null());
        assert_eq!(output["width"], 128);
        assert_eq!(f.image.requests().len(), 1);
        assert_eq!(f.image.requests()[0].path, "/v1/images/generations");
        assert_eq!(f.image.requests()[0].json["output_format"], "png");
        let id = output["image"].as_str().unwrap();
        assert_eq!(
            f.raw(&format!("/message-assets/{id}")).await?,
            f.image.bytes()
        );
        let url = output["url"].as_str().unwrap();
        assert!(url.contains("signature="), "{output}");
        let meta = f.s.gw.get(&format!("/message-assets/{id}/meta")).await?;
        assert_eq!(meta.data()["img"], id);
        assert!(
            meta.data()["image_url"]
                .as_str()
                .unwrap()
                .contains("signature=")
        );
        let stats = f.s.gw.get("/usage/images?days=7").await?;
        assert_eq!(stats.data()["total"]["generated"], 1);
        assert!((stats.data()["total"]["estimated_usd"].as_f64().unwrap() - 0.00141).abs() < 1e-10);
        assert_eq!(f.s.gw.approval_requests("general").await?, [] as [Value; 0]);
        f.script(
            "Make this picture brighter",
            vec![call(
                "same-bytes-edit",
                "edit_image",
                &json!({"image":id,"prompt":"Make it brighter"}),
            )],
        );
        let sent = f.script.requests.lock().unwrap().len();
        f.run("Make this picture brighter").await?;
        // The next turn's history names the image the previous turn made.
        assert!(
            f.script.requests.lock().unwrap()[sent..].iter().any(|r| r
                .to_string()
                .contains(&format!("\\nattachments: [image:{id}]"))),
            "the next turn must see the generated image id"
        );
        let edited = f.output("same-bytes-edit");
        assert_eq!(edited["parent"], id);
        assert_ne!(
            edited["image"], id,
            "an identical provider image still creates a new version"
        );
        let versions =
            f.s.gw
                .get(&format!("/message-assets/{id}/versions"))
                .await?;
        assert_eq!(versions.data().as_array().unwrap().len(), 2);
        f.finish().await?;
    }
    Ok(())
}
#[tokio::test]
async fn asking_tiers_show_exact_facts_and_denial_never_dispatches() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for access in [Access::AskAlways, Access::AskExceptReads] {
        for decision in ["allow", "deny"] {
            let f = Fixture::start(access, "openai").await?;
            let prompt = "A very complete visual prompt. ".repeat(100);
            f.script(
                "Draw",
                vec![call(
                    "approval",
                    "generate_image",
                    &json!({"prompt":prompt,"size":"1024x1024","quality":"high","images":[]}),
                )],
            );
            let id = paused(&f.s, "general", "Draw").await?;
            let cards = f.s.gw.approval_requests("general").await?;
            assert_eq!(cards.len(), 1);
            let approval = &cards[0]["approval"];
            assert_eq!(approval["action_kind"], "generate_image");
            assert_eq!(
                approval["operation"]["image"],
                json!({"action":"generate","model":"GPT Image 2.5 Sunburst","model_ref":MODEL,"size":"1024x1024","quality":"high","images":[],"mask":null,"prompt":prompt})
            );
            assert!(f.image.requests().is_empty());
            approve(&f.s, "general", decision, None).await?;
            delivered(&f.s, "general", &id).await?;
            assert_eq!(f.image.requests().len(), usize::from(decision == "allow"));
            if decision == "deny" {
                assert!(f.output("approval").to_string().contains("denied"));
            }
            f.finish().await?;
        }
    }
    Ok(())
}
#[tokio::test]
async fn unselected_and_read_only_hide_and_refuse_forced_calls() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for selected in [false, true] {
        let f = Fixture::start(Access::Auto, "openai").await?;
        if !selected {
            f.s.gw
                .send(
                    reqwest::Method::PUT,
                    "/settings/image-model",
                    Some(json!({"selected":null}).to_string()),
                )
                .await?;
        }
        f.script("Forced picture", vec![generate("forced")]);
        let reply=f.s.gw.post("/messages",json!({"chat_id":"general","text":"Forced picture","client_message_id":uuid::Uuid::new_v4().to_string(),"access_mode":if selected{"read_only"}else{"auto"}})).await?;
        let id = f.s.gw.accepted_turn(reply.data()).await?;
        delivered(&f.s, "general", &id).await?;
        for request in f.script.requests.lock().unwrap().iter() {
            assert!(
                !request["tools"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|t| t["name"] == "generate_image" || t["name"] == "edit_image")
            );
        }
        assert!(f.image.requests().is_empty());
        assert_eq!(f.output("forced")["error"]["code"], "tool_unavailable");
        f.finish().await?;
    }
    Ok(())
}
#[tokio::test]
async fn provider_errors_return_message_once_without_assets_or_usage() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for status in [400, 500] {
        let f = Fixture::start(Access::Auto, "openai").await?;
        f.image
            .fail(status, "The image provider declined this prompt.");
        f.script("Fail picture", vec![generate("failed")]);
        f.run("Fail picture").await?;
        let output = f.output("failed");
        assert_eq!(
            output["error"]["message"],
            "The image provider declined this prompt."
        );
        assert_eq!(f.image.requests().len(), 1);
        let stats = f.s.gw.get("/usage/images?days=7").await?;
        assert_eq!(stats.data()["total"]["generated"], 0);
        assert!(output["image"].is_null());
        assert_eq!(f.stored_images().await?, 0);
        f.finish().await?;
    }
    Ok(())
}

async fn paused_card(f: &Fixture, prompt: &str) -> Result<(String, Value), HarnessError> {
    let turn = paused(&f.s, "general", prompt).await?;
    let cards = f.s.gw.approval_requests("general").await?;
    assert_eq!(cards.len(), 1);
    Ok((turn, cards[0]["approval"]["operation"]["image"].clone()))
}
#[tokio::test]
async fn approval_cards_show_the_size_quality_and_inputs_sent() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let f = Fixture::start(Access::AskAlways, "openai").await?;
    let folder = f.s.sandbox.chat_folder("general")?;
    std::fs::write(folder.join("harbor.png"), f.image.bytes())?;
    f.select("qwen", "qwen/qwen-image-3.0").await?;
    let args = json!({"image":"harbor.png","prompt":"Paint the harbor at dusk"});
    f.script(
        "Repaint the harbor",
        vec![call("no-quality", "edit_image", &args)],
    );
    let (turn, card) = paused_card(&f, "Repaint the harbor").await?;
    let input = card["images"][0]
        .as_str()
        .expect("the card names its input image")
        .to_owned();
    assert_eq!(
        card,
        json!({"action":"edit","model":"Qwen-Image 3.0","model_ref":"qwen/qwen-image-3.0","size":"auto","quality":null,"images":[input],"mask":null,"prompt":"Paint the harbor at dusk"})
    );
    assert_eq!(
        f.raw(&format!("/message-assets/{input}")).await?,
        f.image.bytes()
    );
    approve(&f.s, "general", "allow", None).await?;
    delivered(&f.s, "general", &turn).await?;
    let requests = f.image.requests();
    let request = requests.last().unwrap();
    assert_eq!(request.json["size"], "auto");
    assert!(request.json.get("quality").is_none());
    assert_eq!(
        request.json["image"][0],
        format!("data:image/png;base64,{}", STANDARD.encode(f.image.bytes()))
    );
    assert_eq!(f.output("no-quality")["parent"], input);

    f.select("openai", MODEL).await?;
    for (id, prompt, args, expected) in [
        (
            "defaults",
            "Draw with defaults",
            json!({"prompt":"A red kite"}),
            json!({"size":null,"quality":"high","background":null}),
        ),
        (
            "automatic",
            "Draw automatically",
            json!({"prompt":"A red kite","size":"auto","quality":"auto"}),
            json!({"size":"auto","quality":"auto","background":null}),
        ),
        (
            "transparent",
            "Draw a cut-out kite",
            json!({"prompt":"A red kite","background":"transparent"}),
            json!({"size":null,"quality":"high","background":"transparent"}),
        ),
    ] {
        f.script(prompt, vec![call(id, "generate_image", &args)]);
        let (turn, card) = paused_card(&f, prompt).await?;
        for key in ["size", "quality", "background"] {
            assert_eq!(card[key], expected[key], "{id} {key}");
        }
        approve(&f.s, "general", "allow", None).await?;
        delivered(&f.s, "general", &turn).await?;
        let requests = f.image.requests();
        let request = requests.last().unwrap();
        for key in ["size", "quality", "background"] {
            assert_eq!(request.json[key], expected[key], "{id} {key}");
        }
    }
    let stats = f.s.gw.get("/usage/images?days=7").await?;
    let row = stats.data()["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["model_ref"] == MODEL)
        .unwrap();
    assert!((row["estimated_usd"].as_f64().unwrap() - 3.0 * 0.00141).abs() < 1e-10);
    f.finish().await
}
#[tokio::test]
async fn approval_cards_show_the_default_ratio_sent() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let f = Fixture::start(Access::AskAlways, "openai").await?;
    f.select("google", "google/gemini-nano-banana-2.1").await?;
    let args = json!({"prompt":"A red kite","background":"opaque"});
    f.script(
        "Draw a square kite",
        vec![call("ratio", "generate_image", &args)],
    );
    let (turn, card) = paused_card(&f, "Draw a square kite").await?;
    assert_eq!(card["size"], "1:1");
    assert_eq!(card["quality"], "1K");
    assert!(card.get("background").is_none());
    approve(&f.s, "general", "allow", None).await?;
    delivered(&f.s, "general", &turn).await?;
    let requests = f.image.requests();
    let request = requests.last().unwrap();
    assert_eq!(request.json["response_format"]["aspect_ratio"], "1:1");
    assert!(request.json["response_format"].get("background").is_none());
    assert!(request.json.get("background").is_none());
    f.finish().await
}
