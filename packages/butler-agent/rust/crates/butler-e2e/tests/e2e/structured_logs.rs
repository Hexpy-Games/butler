//! LOG-01..07, LOG-SEC-01 and LOG-IDLE-01: public gateway and durable storage.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use crate::idle_resources::writes::quiet_after_settle;
use butler_e2e::e2e::{HarnessError, scenario::Setup};
use serde_json::{Value, json};
use std::time::Duration;

async fn configure(
    s: &butler_e2e::e2e::scenario::Scenario,
    level: &str,
) -> Result<Value, HarnessError> {
    let r =
        s.gw.send(
            reqwest::Method::PUT,
            "/logs/config",
            Some(json!({"level":level,"category_levels":{}}).to_string()),
        )
        .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    Ok(r.data().clone())
}

#[tokio::test]
async fn logs_records_gateway_requests_at_standard() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-01")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    s.gw.patch(
        "/settings?token=should-never-be-written",
        json!({"reduce_motion":true}),
    )
    .await?;
    assert_eq!(s.gw.get("/settings").await?.status, 200);
    let r = s.gw.get("/logs?category=http.server").await?;
    assert_eq!(r.status, 200, "{}", r.text);
    let rows = r.data()["rows"].as_array().unwrap();
    let row = rows
        .iter()
        .find(|r| r["event"] == "span.end" && r["attrs"]["method"] == "PATCH")
        .unwrap();
    for field in [
        "ts",
        "level",
        "process",
        "category",
        "event",
        "msg",
        "duration_ms",
    ] {
        assert!(!row[field].is_null(), "{field}: {row}");
    }
    assert_eq!(row["event"], "span.end");
    assert_eq!(row["process"], "agent");
    assert_eq!(row["attrs"]["route"], "/settings");
    assert_eq!(row["attrs"]["status"], 200);
    assert!(row["duration_ms"].as_f64().unwrap() >= 0.0);
    assert!(rows.iter().all(|r| r["attrs"]["method"] != "GET"));
    assert!(row.get("content").is_none());
    assert!(!r.text.contains("should-never-be-written"));
    s.finish().await
}

#[tokio::test]
async fn logs_level_lowering_deletes_verbose_dirs() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-02")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    configure(&s, "full").await?;
    s.gw.get("/health").await?;
    let r = configure(&s, "standard").await?;
    assert!(r["freed_bytes"].as_u64().unwrap() > 0);
    for name in ["debug", "bodies"] {
        assert!(!s.sandbox.data.join("logs/agent").join(name).exists());
    }
    s.finish().await
}

#[tokio::test]
async fn logs_clear_reports_only_agent_bytes_and_publishes_event() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("LOG-CLEAR")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    let app = s.sandbox.data.join("logs/app/bodies");
    std::fs::create_dir_all(&app)?;
    let sentinel = app.join("owned-by-app.zst");
    std::fs::write(&sentinel, vec![0; 1024 * 1024])?;
    let r = s.gw.send(reqwest::Method::DELETE, "/logs", None).await?;
    assert_eq!(r.status, 200, "{}", r.text);
    assert!(r.data().get("freed_bytes").is_none());
    let freed = r.data()["agent_freed_bytes"].as_u64().unwrap();
    assert!((1..1024 * 1024).contains(&freed), "{freed}");
    assert!(sentinel.exists(), "App owns its cleanup");
    let events = s.gw.get("/events?cursor=0").await?;
    assert!(events.text.contains("logs.cleared"), "{}", events.text);
    let generation = s.gw.get("/logs/config").await?.data()["clear_generation"].clone();
    assert!(generation.is_string());
    s.restart().await?;
    assert_eq!(
        s.gw.get("/logs/config").await?.data()["clear_generation"],
        generation
    );
    s.finish().await
}

#[tokio::test]
async fn logs_full_reverts_on_restart_and_expiry() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("LOG-03")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    configure(&s, "detailed").await?;
    let r = configure(&s, "full").await?;
    assert!(r["full_expires_at"].is_string());
    s.restart().await?;
    assert_eq!(
        s.gw.get("/logs/config").await?.data()["effective"]["level"],
        "detailed"
    );
    configure(&s, "full").await?;
    let blocked = s.sandbox.data.join("logs/agent/bodies");
    std::fs::create_dir_all(blocked.parent().unwrap())?;
    std::fs::write(&blocked, b"blocked")?;
    let r = s.gw.post("/internal/e2e/logs/expire", json!({})).await?;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(
        s.gw.get("/logs/config").await?.data()["effective"]["level"],
        "detailed"
    );
    tokio::time::timeout(Duration::from_secs(5), async {
        while s.gw.get("/settings").await?.data()["log_level"] != "detailed" {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Ok::<(), HarnessError>(())
    })
    .await
    .unwrap()?;
    assert!(blocked.is_file());
    std::fs::remove_file(&blocked)?;
    std::fs::create_dir(&blocked)?;
    std::fs::write(blocked.join("pending.zst"), b"pending cleanup")?;
    let start = std::time::Instant::now();
    while blocked.exists() && start.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!blocked.exists());
    s.finish().await
}

#[tokio::test]
async fn logs_developer_mode_required() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-06")?.start().await?;
    for path in [
        "/logs",
        "/logs/live",
        "/logs/storage",
        "/logs/config",
        "/logs/bodies/unknown",
    ] {
        let r = s.gw.get(path).await?;
        assert_eq!(r.status, 403, "{path}: {}", r.text);
        assert_eq!(r.error_code(), Some("developer_mode_required"));
    }
    for method in [reqwest::Method::PUT, reqwest::Method::DELETE] {
        let path = if method == reqwest::Method::PUT {
            "/logs/config"
        } else {
            "/logs"
        };
        assert_eq!(
            s.gw.send(method, path, Some("{}".into())).await?.status,
            403
        );
    }
    s.finish().await
}

#[tokio::test]
async fn logs_export_manifest() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-07")?.start().await?;
    let response =
        s.gw.http()
            .post(format!("{}/logs/export", s.gw.base))
            .bearer_auth(&s.gw.token)
            .json(&json!({"include_bodies":true}))
            .send()
            .await?;
    assert_eq!(response.status(), 200);
    let bytes = response.bytes().await?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let manifest: Value =
        serde_json::from_reader(archive.by_name("manifest.json").unwrap()).unwrap();
    assert_eq!(manifest["version"], 1);
    assert_eq!(manifest["include_bodies"], false);
    assert!(archive.file_names().all(|n| !n.contains("/bodies/")));
    s.finish().await
}

#[tokio::test]
async fn logs_idle_zero_writes() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-IDLE-01")?.start().await?;
    s.gw.patch("/settings", json!({"reduce_motion":true}))
        .await?;
    let (mut watch, ()) = quiet_after_settle(
        &s.sandbox.data,
        Some(&s.gw),
        &[],
        async || Ok(()),
        Duration::from_secs(2),
    )
    .await?;
    watch.assert_unchanged();
    eprintln!("LOG-IDLE-01 window_s=2 written_bytes=0");
    s.finish().await
}

#[tokio::test]
async fn logs_gateway_and_pairing_credentials_are_scrubbed() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let provider_key = "registered-provider-literal-credential";
    let s = Setup::new("LOG-SEC-01")?
        .env("OPENAI_API_KEY", provider_key)
        .start()
        .await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    configure(&s, "full").await?;
    let admin = butler_e2e::e2e::security::AdminClient::new(
        s.gw.clone(),
        s.agent.launch.admin_credential().unwrap(),
    );
    let issued = admin
        .send(reqwest::Method::POST, "/security/pairing", None, &[])
        .await?;
    assert_eq!(issued.status, 200);
    let pin = issued.data()["code"].as_str().unwrap();
    let path = format!("/log-probe/{}/{pin}/{provider_key}", s.gw.token);
    assert_eq!(s.gw.post(&path, json!({})).await?.status, 404);
    let logs = s.gw.get("/logs?category=http.server").await?;
    assert!(logs.data()["rows"].as_array().unwrap().iter().any(|r| {
        r["attrs"]["route"]
            .as_str()
            .is_some_and(|r| r == "<unmatched>")
    }));
    let secrets = [s.gw.token.as_str(), pin, provider_key];
    for secret in secrets {
        assert!(!logs.text.contains(secret));
    }
    let response =
        s.gw.http()
            .post(format!("{}/logs/export", s.gw.base))
            .bearer_auth(&s.gw.token)
            .json(&json!({"include_bodies":true}))
            .send()
            .await?;
    assert_eq!(response.status(), 200);
    let bytes = response.bytes().await?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    for n in 0..archive.len() {
        use std::io::Read;
        let mut file = archive.by_index(n).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        let bytes = if file.name().ends_with(".zst") {
            zstd::decode_all(bytes.as_slice())?
        } else {
            bytes
        };
        for secret in secrets {
            assert!(!String::from_utf8_lossy(&bytes).contains(secret));
        }
    }
    s.finish().await
}

#[tokio::test]
async fn logs_live_closes_with_gateway() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut s = Setup::new("LOG-LIVE")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    let mut response =
        s.gw.http()
            .get(format!("{}/logs/live", s.gw.base))
            .bearer_auth(&s.gw.token)
            .send()
            .await?;
    assert_eq!(response.status(), 200);
    s.gw.patch("/settings", json!({"reduce_motion":true}))
        .await?;
    let frame = tokio::time::timeout(Duration::from_secs(5), async {
        let mut frame = String::new();
        while !frame.contains("\n\n") {
            let chunk = response
                .chunk()
                .await?
                .expect("live stream ended before a record");
            frame.push_str(&String::from_utf8_lossy(&chunk));
        }
        Ok::<_, reqwest::Error>(frame)
    })
    .await
    .unwrap()?;
    let row: Value = serde_json::from_str(
        frame
            .lines()
            .find_map(|line| line.strip_prefix("data:"))
            .unwrap()
            .trim(),
    )
    .unwrap();
    assert_eq!(row["process"], "agent");
    s.agent.terminate().await?;
    tokio::time::timeout(Duration::from_secs(5), async {
        while response.chunk().await?.is_some() {}
        Ok::<_, reqwest::Error>(())
    })
    .await
    .unwrap()?;
    s.finish().await
}

#[tokio::test]
async fn logs_rejected_requests_never_store_raw_paths() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-ADMISSION")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    configure(&s, "detailed").await?;
    let path = format!("/{}", uuid::Uuid::new_v4().to_string().repeat(150));
    let response =
        s.gw.http()
            .post(format!("{}{path}", s.gw.base))
            .header("origin", "https://untrusted.example")
            .body("probe")
            .send()
            .await?;
    assert!(!response.status().is_success());
    let rows = s.gw.get("/logs?category=http.server").await?;
    assert!(!rows.text.contains(&path));
    let rejected = rows.data()["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["attrs"]["method"] == "POST" && r["attrs"]["route"] == "<unmatched>")
        .unwrap();
    assert_eq!(rejected["level"], "DEBUG");
    s.finish().await
}

#[tokio::test]
async fn logs_uppercase_override_is_normalized() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-LEVEL-CASE")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    let r =
        s.gw.send(
            reqwest::Method::PUT,
            "/logs/config",
            Some(json!({"level":"standard","category_levels":{"turn":"DEBUG"}}).to_string()),
        )
        .await?;
    assert_eq!(r.status, 200, "{}", r.text);
    assert_eq!(r.data()["effective"]["category_levels"]["turn"], "debug");
    s.finish().await
}

#[tokio::test]
async fn logs_live_ends_when_developer_mode_disabled() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-LIVE-DISABLE")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    let mut response =
        s.gw.http()
            .get(format!("{}/logs/live", s.gw.base))
            .bearer_auth(&s.gw.token)
            .send()
            .await?;
    assert_eq!(response.status(), 200);
    s.gw.patch("/settings", json!({"diagnostics_enabled":false}))
        .await?;
    tokio::time::timeout(Duration::from_secs(5), async {
        while response.chunk().await?.is_some() {}
        Ok::<_, reqwest::Error>(())
    })
    .await
    .unwrap()?;
    s.finish().await
}

#[tokio::test]
async fn logs_use_router_templates_for_ids() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let s = Setup::new("LOG-ROUTES")?.start().await?;
    s.gw.patch("/settings", json!({"diagnostics_enabled":true}))
        .await?;
    configure(&s, "detailed").await?;
    let templates = butler_gateway::gateway::http_route_templates();
    for template in &templates {
        let path = template
            .split('/')
            .map(|part| {
                if part.starts_with('{') {
                    "00000000-0000-4000-8000-000000000000"
                } else {
                    part
                }
            })
            .collect::<Vec<_>>()
            .join("/");
        s.gw.send(reqwest::Method::HEAD, &path, None).await?;
    }
    s.gw.post("/authority-permissions/revoke", json!({}))
        .await?;
    let mut routes = std::collections::BTreeSet::new();
    let mut cursor = None;
    loop {
        let mut path = "/logs?category=http.server&limit=1000".to_owned();
        if let Some(cursor) = cursor {
            path.push_str(&format!("&cursor={cursor}"));
        }
        let page = s.gw.get(&path).await?;
        for row in page.data()["rows"].as_array().unwrap() {
            if row["attrs"]["method"] == "HEAD" {
                let route = row["attrs"]["route"].as_str().unwrap();
                assert_ne!(route, "<unmatched>", "{row}");
                routes.insert(route.to_owned());
            }
            if row["attrs"]["method"] == "POST" {
                assert_eq!(row["attrs"]["route"], "/authority-permissions/revoke");
            }
        }
        cursor = page.data()["cursor"].as_str().map(str::to_owned);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(routes, templates.into_iter().map(str::to_owned).collect());
    s.finish().await
}

#[path = "structured_logs_completion.rs"]
mod completion;

#[path = "structured_logs_cli.rs"]
mod cli;
