//! Authentic Luna replay of the owner's normal conversation; no live network.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use butler_e2e::e2e::{HarnessError, scenario::Setup, security::AdminClient};
use reqwest::Method;
use serde_json::{Value, json};
use std::time::Duration;

const REQUEST: &str = "네이버지도에서 중앙탑 → 떡버무리 → 충주댐 → 수주팔봉 순서로 차량 경로를 짜고, 결과 화면을 캡처해서 보여줘.";

#[tokio::test]
async fn luna_naver_route_replays_pixels_actions_attachment_and_release() -> Result<(), HarnessError>
{
    butler_e2e::gate!();
    let s = Setup::new("BROWSER-NAVER")?
        .cassette("BROWSER-NAVER")
        .start()
        .await?;
    let admin = AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    let stream = reqwest::Client::new()
        .get(format!("{}/internal/browser-host", s.gw.base))
        .bearer_auth(&s.gw.token)
        .header("x-butler-admin", &admin.admin)
        .send()
        .await?;
    let host = tokio::spawn(serve_host(stream, admin));
    s.turn("general", REQUEST).await?;
    match tokio::time::timeout(Duration::from_secs(30), host).await {
        Ok(result) => result.unwrap()?,
        Err(_) => {
            eprintln!(
                "Provider requests before replay stall: {}",
                s.provider()?.requests().len()
            );
            s.finish().await?;
            return Err(butler_e2e::e2e::harness_error(
                "native replay did not finish",
            ));
        }
    }
    let messages = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            let messages = s.gw.messages("general").await?;
            if messages.iter().any(|m| {
                m["role"] == "assistant"
                    && m["attachments"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|a| a["kind"] == "image"))
            }) {
                break Ok::<_, HarnessError>(messages);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap()?;
    assert!(messages.iter().any(|m| {
        m["attachments"].as_array().is_some_and(|a| {
            a.iter().any(|a| {
                a["kind"] == "image"
                    && a["mime_type"] == "image/jpeg"
                    && a["size_bytes"].as_u64().unwrap() > 0
            })
        })
    }));
    assert!(
        messages
            .iter()
            .any(|m| m["text"].as_str().is_some_and(|text| text.contains("![")))
    );
    assert_pixel_requests(&s.provider()?.requests());
    s.finish().await
}

fn assert_pixel_requests(requests: &[Value]) {
    let mut seen = std::collections::HashSet::new();
    let mut images = 0;
    let mut captures = 0;
    for request in requests {
        for item in request["input"].as_array().unwrap() {
            if item["type"] != "function_call_output"
                || !seen.insert(item["call_id"].as_str().unwrap().to_owned())
            {
                continue;
            }
            let Some(parts) = item["output"].as_array() else {
                continue;
            };
            let result: Value = serde_json::from_str(
                parts.iter().find(|p| p["type"] == "input_text").unwrap()["text"]
                    .as_str()
                    .unwrap(),
            )
            .unwrap();
            if result["output"]["schema"] == "butler.browser-capture.v1"
                && result["output"]["status"] == "ok"
            {
                assert!(parts.iter().any(|p| p["type"] == "input_image"));
                assert!(result["output"]["source_observation"].is_string());
                assert!(
                    result["output"]["next"]
                        .as_str()
                        .unwrap()
                        .contains("retain the pictured page state")
                );
                assert_eq!(
                    result["output"]["untrusted_content"]["fields"]
                        .as_array()
                        .unwrap()
                        .len(),
                    4
                );
                captures += 1;
            }
            if result["output"]["schema"] != "butler.browser-observation.v1"
                || result["output"]["status"] != "ok"
            {
                continue;
            }
            assert!(
                parts.iter().any(|p| p["type"] == "input_image"
                    && p["image_url"]
                        .as_str()
                        .is_some_and(|url| url.starts_with("data:image/jpeg;base64,"))),
                "every fresh observation must reach the model as pixels"
            );
            images += 1;
        }
    }
    assert_eq!(
        images, 15,
        "all recorded native observations, with no lost images"
    );
    assert_eq!(
        captures, 1,
        "the actual reply crop reaches the model for review"
    );
}

async fn serve_host(mut stream: reqwest::Response, admin: AdminClient) -> Result<(), HarnessError> {
    let calls: Vec<Value> =
        serde_json::from_str(include_str!("../../fixtures/browser-route/naver-host.json"))?;
    let last = calls
        .iter()
        .rev()
        .find(|c| c["frame"]["op"] == "tab.observe")
        .unwrap();
    let values: Vec<_> = last["result"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|n| n["value"].as_str())
        .collect();
    assert_eq!(
        values,
        [
            "충주탑평리칠층석탑",
            "떡버무리",
            "충주댐 벚꽃길",
            "수주팔봉"
        ]
    );
    assert!(
        last["result"]["text"]
            .as_str()
            .unwrap()
            .contains("1 시간 5 분 43km")
    );
    let capture = calls
        .iter()
        .find(|c| c["frame"]["op"] == "tab.screenshot")
        .unwrap();
    assert_eq!(
        capture["frame"]["args"]["region"],
        json!([51, 0, 973, 640]),
        "recorded crop retains complete map and summary, excluding navigation"
    );
    let mut buffer = String::new();
    let mut active = std::collections::HashSet::new();
    let mut last_act = None;
    for recorded in &calls {
        let frame = loop {
            let frame =
                crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await?;
            if frame["op"] == "use.started" {
                active.insert(frame["id"].as_str().unwrap().to_owned());
                continue;
            }
            if frame["op"] == "use.ended" {
                assert!(active.remove(frame["args"]["id"].as_str().unwrap()));
                continue;
            }
            if frame["op"] == "use.finished" {
                assert!(active.is_empty());
                continue;
            }
            break frame;
        };
        assert_eq!(frame["session"], "general");
        assert_eq!(frame["op"], recorded["frame"]["op"]);
        if frame["op"] == "tab.observe" {
            let expected = super::browser_delegation::expected_pixels(&frame, last_act.as_ref());
            assert_eq!(frame["args"]["include_image"], expected);
        }
        if frame["op"] == "tab.act" {
            last_act = Some((frame["args"].clone(), recorded["result"].clone()));
        }
        for key in [
            "url",
            "steps",
            "observation",
            "ref",
            "region",
            "scope",
            "look",
        ] {
            assert_eq!(
                frame["args"][key], recorded["frame"]["args"][key],
                "replayed native {key}"
            );
        }
        if frame["op"] == "tab.open" {
            let tab = json!({"id":recorded["result"]["tab"],"owner":"conversation:general","profile":"signed_out","epoch":1,"holder":"agent","inUse":false,"url":recorded["result"]["url"]});
            admin
                .send(
                    Method::POST,
                    "/internal/browser-host/events",
                    Some(json!({"tabs":[tab]})),
                    &[],
                )
                .await?;
        }
        let response = admin
            .send(
                Method::POST,
                &format!(
                    "/internal/browser-host/results/{}",
                    frame["id"].as_str().unwrap()
                ),
                Some(recorded["result"].clone()),
                &[],
            )
            .await?;
        assert_eq!(response.status, 200);
    }
    loop {
        let frame = crate::browser_delegation_support::next_frame(&mut stream, &mut buffer).await?;
        if frame["op"] == "use.ended" {
            assert!(active.remove(frame["args"]["id"].as_str().unwrap()));
        } else {
            assert_eq!(frame["op"], "use.finished");
            assert!(active.is_empty());
            break;
        }
    }
    Ok(())
}
