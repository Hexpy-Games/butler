use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};

#[tokio::test]
async fn options_and_prices_follow_the_catalog_rows() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    async fn select(f: &Fixture, provider: &str, model: &str) -> Result<(), HarnessError> {
        let key =
            f.s.gw
                .post(
                    "/credentials",
                    json!({"provider_id":provider,"api_key":"provider-image-stub"}),
                )
                .await?;
        assert_eq!(key.status, 201, "{}", key.text);
        let selection = json!({"model_ref":model,"credential_id":key.data()["credential"]["id"]});
        let registered =
            f.s.gw
                .post("/settings/image-model/registered", selection.clone())
                .await?;
        assert_eq!(registered.status, 200, "{}", registered.text);
        let selected =
            f.s.gw
                .send(
                    reqwest::Method::PUT,
                    "/settings/image-model",
                    Some(selection.to_string()),
                )
                .await?;
        assert_eq!(selected.status, 200, "{}", selected.text);
        Ok(())
    }

    let f = Fixture::start(Access::Auto, "openai").await?;
    f.script(
        "Draw a sailboat",
        vec![call(
            "auto-quality",
            "generate_image",
            &json!({"prompt":"A sailboat","quality":"auto"}),
        )],
    );
    f.run("Draw a sailboat").await?;
    assert_eq!(f.output("auto-quality")["status"], "ok");
    assert_eq!(f.image.requests()[0].json["quality"], "auto");
    let settings = f.s.gw.get("/settings/image-model").await?;
    let openai = settings.data()["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["model_ref"] == MODEL)
        .unwrap();
    assert!(
        openai["accepted_qualities"]
            .as_array()
            .unwrap()
            .contains(&json!("auto"))
    );
    assert!(
        !openai["qualities"]
            .as_array()
            .unwrap()
            .contains(&json!("auto"))
    );

    let qwen = "qwen/qwen-image-3.0-pro";
    select(&f, "qwen", qwen).await?;
    let large = tokio::task::spawn_blocking(|| {
        let mut bytes = std::io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            2048,
            2048,
            image::Rgba([201, 202, 203, 204]),
        ))
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
        bytes.into_inner()
    })
    .await
    .map_err(|e| HarnessError(e.to_string()))?;
    f.image.respond(
        json!({"data":[{"b64_json":STANDARD.encode(large)}]})
            .to_string()
            .into_bytes(),
        false,
    );
    f.script(
        "Draw a large harbor",
        vec![call(
            "qwen-large",
            "generate_image",
            &json!({"prompt":"A harbor at dawn","size":"2048x2048"}),
        )],
    );
    f.run("Draw a large harbor").await?;
    let large = f.output("qwen-large");
    let image = large["image"].as_str().unwrap();
    assert_eq!(f.image.requests().last().unwrap().json["size"], "2048x2048");
    let stats = f.s.gw.get("/usage/images?days=7").await?;
    let row = stats.data()["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["model_ref"] == qwen)
        .unwrap();
    assert!((row["estimated_usd"].as_f64().unwrap() - 0.075).abs() < 1e-9);

    f.image.respond(
        json!({"data":[{"b64_json":STANDARD.encode(f.image.bytes())}]})
            .to_string()
            .into_bytes(),
        false,
    );
    f.script(
        "Draw a small harbor",
        vec![call(
            "qwen-small",
            "generate_image",
            &json!({"prompt":"A harbor at dusk","images":[image],"size":"1024x1024"}),
        )],
    );
    f.run("Draw a small harbor").await?;
    let stats = f.s.gw.get("/usage/images?days=7").await?;
    let row = stats.data()["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["model_ref"] == qwen)
        .unwrap();
    assert!((row["estimated_usd"].as_f64().unwrap() - (0.075 + 0.04 + 0.003)).abs() < 1e-9);

    let xai = "xai/grok-imagine-image-2.0";
    select(&f, "xai", xai).await?;
    f.script(
        "Draw a lighthouse",
        vec![call(
            "xai-2k",
            "generate_image",
            &json!({"prompt":"A lighthouse","quality":"2K"}),
        )],
    );
    f.run("Draw a lighthouse").await?;
    let generated = f.output("xai-2k");
    let image = generated["image"].as_str().unwrap();
    assert_eq!(f.image.requests().last().unwrap().json["resolution"], "2k");
    f.script(
        "Relight the lighthouse",
        vec![call(
            "xai-15k",
            "edit_image",
            &json!({"prompt":"Light the lamp","image":image,"quality":"1.5K"}),
        )],
    );
    f.run("Relight the lighthouse").await?;
    assert_eq!(
        f.image.requests().last().unwrap().json["resolution"],
        "1.5k"
    );
    let stats = f.s.gw.get("/usage/images?days=7").await?;
    let row = stats.data()["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["model_ref"] == xai)
        .unwrap();
    assert!((row["estimated_usd"].as_f64().unwrap() - (0.06 + 0.07 + 0.01)).abs() < 1e-9);
    f.finish().await
}

#[tokio::test]
async fn xai_and_qwen_generate_and_edit_with_provider_wires() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    for (provider, model, size) in [
        ("xai", "xai/grok-imagine-image-2.0", "1:1"),
        ("qwen", "qwen/qwen-image-3.0", "1024x1024"),
    ] {
        let f = Fixture::start(Access::Auto, "openai").await?;
        let key =
            f.s.gw
                .post(
                    "/credentials",
                    json!({"provider_id":provider,"api_key":"provider-image-stub"}),
                )
                .await?;
        assert_eq!(key.status, 201, "{}", key.text);
        let registered =
            f.s.gw
                .post(
                    "/settings/image-model/registered",
                    json!({"model_ref":model,"credential_id":key.data()["credential"]["id"]}),
                )
                .await?;
        assert_eq!(registered.status, 200, "{}", registered.text);
        let selected =
            f.s.gw
                .send(
                    reqwest::Method::PUT,
                    "/settings/image-model",
                    Some(
                        json!({"model_ref":model,"credential_id":key.data()["credential"]["id"]})
                            .to_string(),
                    ),
                )
                .await?;
        assert_eq!(selected.status, 200, "{}", selected.text);
        f.script(
            "Draw a kite",
            vec![call(
                "provider-gen",
                "generate_image",
                &json!({"prompt":"A red kite","size":size}),
            )],
        );
        f.run("Draw a kite").await?;
        let generated = f.output("provider-gen");
        assert_eq!(generated["status"], "ok", "{generated}");
        let image = generated["image"].as_str().unwrap();
        assert_eq!(
            f.raw(&format!("/message-assets/{image}")).await?,
            f.image.bytes()
        );
        f.script(
            "Edit the kite",
            vec![call(
                "provider-edit",
                "edit_image",
                &json!({"image":image,"prompt":"Make it blue","size":size}),
            )],
        );
        f.run("Edit the kite").await?;
        let edited = f.output("provider-edit");
        assert_eq!(edited["status"], "ok", "{edited}");
        let id = edited["image"].as_str().unwrap();
        assert_eq!(
            f.raw(&format!("/message-assets/{id}")).await?,
            f.image.bytes()
        );
        let requests = f.image.requests();
        assert_eq!(requests.len(), 2);
        if provider == "xai" {
            assert_eq!(requests[0].path, "/v1/images/generations");
            assert_eq!(requests[0].json["aspect_ratio"], size);
            assert_eq!(requests[0].json["resolution"], "1k");
            assert_eq!(requests[1].path, "/v1/images/edits");
            assert!(
                requests[1].json["images"][0]["url"]
                    .as_str()
                    .unwrap()
                    .starts_with("data:image/")
            );
        } else {
            assert!(
                requests
                    .iter()
                    .all(|r| r.path == "/compatible-mode/v1/images/generations"
                        && r.json.get("quality").is_none())
            );
            assert!(
                requests[1].json["image"][0]
                    .as_str()
                    .unwrap()
                    .starts_with("data:image/")
            );
        }
        f.finish().await?;
    }
    Ok(())
}

#[tokio::test]
async fn zai_images_are_stored_and_failures_are_reported() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let f = Fixture::start(Access::Auto, "openai").await?;
    let key =
        f.s.gw
            .post(
                "/credentials",
                json!({"provider_id":"zai-api","api_key":"provider-image-stub"}),
            )
            .await?;
    assert_eq!(key.status, 201, "{}", key.text);
    let selection = json!({
        "model_ref":"zai-api/glm-image",
        "credential_id":key.data()["credential"]["id"]
    });
    let registered =
        f.s.gw
            .post("/settings/image-model/registered", selection.clone())
            .await?;
    assert_eq!(registered.status, 200, "{}", registered.text);
    let selected =
        f.s.gw
            .send(
                reqwest::Method::PUT,
                "/settings/image-model",
                Some(selection.to_string()),
            )
            .await?;
    assert_eq!(selected.status, 200, "{}", selected.text);

    let args = json!({"prompt":"A red kite","size":"1568x1056"});
    f.script(
        "Draw a kite",
        vec![call("zai-gen", "generate_image", &args)],
    );
    f.run("Draw a kite").await?;
    let generated = f.output("zai-gen");
    assert_eq!(generated["status"], "ok", "{generated}");
    let image = generated["image"].as_str().unwrap();
    assert_eq!(
        f.raw(&format!("/message-assets/{image}")).await?,
        f.image.bytes()
    );
    let requests = f.image.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].path, "/api/paas/v4/images/generations");
    assert_eq!(
        requests[0].authorization.as_deref(),
        Some("Bearer provider-image-stub")
    );
    assert_eq!(
        requests[0].json,
        json!({"model":"glm-image","prompt":"A red kite","size":"1568x1056","quality":"hd"})
    );

    f.script(
        "Edit the kite",
        vec![call(
            "zai-edit",
            "edit_image",
            &json!({"image":image,"prompt":"Make it blue"}),
        )],
    );
    f.run("Edit the kite").await?;
    assert_eq!(
        f.output("zai-edit")["error"]["code"],
        "image_edit_unsupported"
    );
    assert_eq!(f.image.requests().len(), 1);

    f.image.respond(
        json!({"data":[{"url":format!("{}/files/expired.png", f.image.base)}]})
            .to_string()
            .into_bytes(),
        false,
    );
    f.script(
        "Draw another kite",
        vec![call("zai-expired", "generate_image", &args)],
    );
    f.run("Draw another kite").await?;
    assert_eq!(f.output("zai-expired")["error"]["code"], "image_transport");

    f.image.respond(
        json!({"data":[],"content_filter":[{"role":"assistant","level":1}]})
            .to_string()
            .into_bytes(),
        false,
    );
    f.script(
        "Draw a filtered kite",
        vec![call("zai-filtered", "generate_image", &args)],
    );
    f.run("Draw a filtered kite").await?;
    assert_eq!(
        f.output("zai-filtered")["error"]["code"],
        "image_not_returned"
    );

    let refusal = "The image provider declined this prompt.";
    f.image.fail(400, refusal);
    f.script(
        "Draw a refused kite",
        vec![call("zai-refused", "generate_image", &args)],
    );
    f.run("Draw a refused kite").await?;
    let refused = f.output("zai-refused");
    assert_eq!(refused["error"]["code"], "image_provider_error");
    assert_eq!(refused["error"]["message"], refusal);
    assert_eq!(f.stored_images().await?, 1);
    assert_eq!(f.image.requests().len(), 4);
    f.finish().await
}

#[tokio::test]
async fn legacy_image_selection_is_registered_without_rewrite() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let image = ImageServer::start().await?;
    let (url, script, chat) = stub::start().await?;
    let mut s = Setup::new("IMAGE-LEGACY")?
        .access(Access::Auto)
        .stub_cassette(Cassette::load("TOOL-01")?)
        .env("BUTLER_CHATGPT_API_BASE_URL", format!("{url}/v1"))
        .env("OPENAI_BASE_URL", format!("{}/v1", image.base))
        .start()
        .await?;
    let key =
        s.gw.post(
            "/credentials",
            json!({"provider_id":"openai","api_key":"legacy-image-key"}),
        )
        .await?;
    assert_eq!(key.status, 201, "{}", key.text);
    s.agent.terminate().await?;
    let path = s.sandbox.data.join("butler.config.json");
    let credential = key.data()["credential"]["id"].clone();
    let before = tokio::task::spawn_blocking(move || {
        let mut config: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        config["user"]["imageModel"] =
            json!({"model_ref":"openai/gpt-image-2","credential_id":credential});
        config["user"]
            .as_object_mut()
            .unwrap()
            .remove("imageModels");
        let bytes = serde_json::to_vec(&config)?;
        std::fs::write(&path, &bytes)?;
        Ok::<_, HarnessError>((path, bytes))
    })
    .await
    .map_err(|e| HarnessError(e.to_string()))??;
    s.gw = s.agent.start_again().await?;
    let f = Fixture {
        s,
        script,
        image,
        chat,
    };
    let settings = f.s.gw.get("/settings/image-model").await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    assert_eq!(settings.data()["registered"], json!(["openai/gpt-image-2"]));
    assert_eq!(
        settings.data()["selected"]["model_ref"],
        "openai/gpt-image-2"
    );
    assert_eq!(
        settings.data()["selected"]["credential_id"],
        key.data()["credential"]["id"]
    );
    assert_eq!(std::fs::read(before.0)?, before.1);
    f.script(
        "Legacy image",
        vec![call(
            "legacy-gen",
            "generate_image",
            &json!({"prompt":"A red kite"}),
        )],
    );
    f.run("Legacy image").await?;
    let generated = f.output("legacy-gen");
    assert_eq!(generated["status"], "ok", "{generated}");
    assert_eq!(
        f.raw(&format!(
            "/message-assets/{}",
            generated["image"].as_str().unwrap()
        ))
        .await?,
        f.image.bytes()
    );
    let cleared =
        f.s.gw
            .send(
                reqwest::Method::PUT,
                "/settings/image-model",
                Some(json!({"selected":null}).to_string()),
            )
            .await?;
    assert_eq!(cleared.status, 200, "{}", cleared.text);
    let settings = f.s.gw.get("/settings/image-model").await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    assert!(settings.data()["selected"].is_null());
    assert_eq!(settings.data()["registered"], json!(["openai/gpt-image-2"]));
    f.finish().await
}
