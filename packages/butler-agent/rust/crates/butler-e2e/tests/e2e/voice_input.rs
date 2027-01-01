#![allow(clippy::unwrap_used, reason = "E2E assertions")]

use axum::{
    Json, Router,
    body::{Body, Bytes},
    extract::{FromRequest, Multipart, Request, State},
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::{get, post},
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use butler_e2e::e2e::{
    HarnessError,
    gateway::Gateway,
    scenario::{Fixture, Scenario, Setup},
};
use butler_models::models::LOCAL_VOICE_MODELS;
use butler_platform::process_control::{Liveness, liveness, usage::private_children};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

const SETTINGS: &str = "/settings/voice";
const KEY: &str = "voice-provider-stub-key";
const OPENAI: &str = "openai/gpt-transcribe";
const FILES: [&str; 2] = ["ggml-large-v3-turbo-q5_0.bin", "ggml-small-q5_1.bin"];
const BYTES: usize = 4096;
const WORKER: &str = "--private-voice-worker";

#[derive(Default)]
struct StubState {
    calls: Mutex<Vec<Call>>,
    status: AtomicU8,
    download: AtomicU8,
    ranges: AtomicUsize,
}

type Part = (String, Option<String>, Option<String>, Bytes);

struct Call {
    path: String,
    headers: HeaderMap,
    parts: Vec<Part>,
    json: Value,
}

struct Stub {
    base: String,
    state: Arc<StubState>,
    task: tokio::task::JoinHandle<()>,
}

impl Stub {
    async fn start() -> Result<Self, HarnessError> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let base = format!("http://{}", listener.local_addr()?);
        let state = Arc::new(StubState::default());
        let app = Router::new()
            .route("/v1/audio/transcriptions", post(provider))
            .route("/v1/stt", post(provider))
            .route("/v1beta/interactions", post(provider))
            .route("/assets/{file}", get(asset))
            .with_state(state.clone());
        let task = tokio::spawn(async move {
            let _result = axum::serve(listener, app).await;
        });
        Ok(Self { base, state, task })
    }

    async fn scenario(&self, id: &str) -> Result<Scenario, HarnessError> {
        let hash = format!("{:x}", Sha256::digest(vec![42; BYTES]));
        let manifest = json!({
            "assets": FILES.map(|file| json!({"relative":file,"bytes":BYTES,"sha256":hash})),
            "sources": [format!("{}/assets",self.base)]
        });
        Setup::new(id)?
            .fixture(Fixture::Empty)
            .env("OPENAI_BASE_URL", format!("{}/v1", self.base))
            .env("BUTLER_XAI_BASE_URL", format!("{}/v1", self.base))
            .env("BUTLER_GOOGLE_BASE_URL", format!("{}/v1beta", self.base))
            .env("BUTLER_E2E_VOICE_MANIFEST", manifest.to_string())
            .start()
            .await
    }
}

impl Drop for Stub {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn provider(
    State(state): State<Arc<StubState>>,
    request: Request,
) -> (StatusCode, Json<Value>) {
    let path = request.uri().path().to_owned();
    let headers = request.headers().clone();
    let mut parts = Vec::new();
    let mut body = Value::Null;
    let google = path.ends_with("/interactions");
    if google {
        body = Json::<Value>::from_request(request, &()).await.unwrap().0;
    } else {
        let mut multipart = Multipart::from_request(request, &()).await.unwrap();
        while let Some(field) = multipart.next_field().await.unwrap() {
            parts.push((
                field.name().unwrap().to_owned(),
                field.file_name().map(str::to_owned),
                field.content_type().map(str::to_owned),
                field.bytes().await.unwrap(),
            ));
        }
    }
    state.calls.lock().unwrap().push(Call {
        path,
        headers,
        parts,
        json: body,
    });
    let reply = if state.status.load(SeqCst) == 1 {
        (StatusCode::UNAUTHORIZED, json!({}))
    } else if google {
        (
            StatusCode::OK,
            json!({"steps":[{"content":[
                {"type":"text","text":"spo"},{"type":"text","text":"ken"}
            ]}]}),
        )
    } else {
        (StatusCode::OK, json!({"text":"spoken"}))
    };
    (reply.0, Json(reply.1))
}

async fn asset(State(state): State<Arc<StubState>>, headers: HeaderMap) -> Response {
    let start = headers
        .get("range")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("bytes="))
        .and_then(|value| value.strip_suffix('-'))
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut response = Response::builder().header("content-length", BYTES - start);
    if start > 0 {
        state.ranges.fetch_add(1, SeqCst);
        response = response.status(206).header(
            "content-range",
            format!("bytes {start}-{}/{BYTES}", BYTES - 1),
        );
    }
    let mode = state.download.load(SeqCst);
    let body = if mode == 1 && start == 0 {
        use futures_util::{StreamExt as _, stream};
        Body::from_stream(
            stream::once(async { Ok(Bytes::from(vec![42; BYTES / 2])) }).chain(stream::once(
                async {
                    tokio::time::sleep(Duration::from_millis(50)).await;
                    Err(std::io::Error::other("dropped download"))
                },
            )),
        )
    } else {
        Body::from(vec![if mode == 0 { 43 } else { 42 }; BYTES - start])
    };
    response.body(body).unwrap()
}

fn wav(sample: i16, samples: u32) -> Vec<u8> {
    let pcm_bytes = samples * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + pcm_bytes).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\x00\x00\x00\x01\x00\x01\x00\x80\x3e\x00\x00\x00\x7d\x00\x00\x02\x00\x10\x00data");
    wav.extend(pcm_bytes.to_le_bytes());
    wav.extend(sample.to_le_bytes().repeat(samples as usize));
    wav
}

async fn transcription(gw: &Gateway, audio: Vec<u8>) -> Result<Value, HarnessError> {
    Ok(gw
        .http()
        .post(format!("{}/voice/transcriptions", gw.base))
        .bearer_auth(&gw.token)
        .header("content-type", "audio/wav")
        .body(audio)
        .send()
        .await?
        .json()
        .await?)
}

async fn select(gw: &Gateway, selection: Value) -> Result<(), HarnessError> {
    let reply = gw
        .send(reqwest::Method::PUT, SETTINGS, Some(selection.to_string()))
        .await?;
    assert_eq!(reply.status, 200);
    Ok(())
}

async fn register(gw: &Gateway, reference: &str, api_key: &str) -> Result<String, HarnessError> {
    let provider = reference.split_once('/').unwrap().0;
    let key = gw
        .post(
            "/credentials",
            json!({"provider_id":provider,"api_key":api_key}),
        )
        .await?;
    assert!(matches!(key.status, 200 | 201));
    let credential_id = key.data()["credential"]["id"].as_str().unwrap();
    let registration = gw
        .post(
            "/settings/voice/registered",
            json!({
                "model_ref":reference,"credential_id":credential_id
            }),
        )
        .await?;
    assert_eq!(registration.status, 200);
    select(gw, json!({"model_ref":reference})).await?;
    Ok(credential_id.to_owned())
}

async fn download_state(gw: &Gateway, reference: &str, state: &str) -> Result<(), HarnessError> {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            let settings = gw.get(SETTINGS).await?;
            let model = settings.data()["models"]
                .as_array()
                .unwrap()
                .iter()
                .find(|model| model["model_ref"] == reference)
                .unwrap();
            if model["state"] == state {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| HarnessError(format!("Voice download did not reach {state}")))?
}

async fn wait_for_voice_children(pid: u32, count: usize) -> Result<(), HarnessError> {
    tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if private_children(pid, WORKER)?.is_none_or(|children| children.len() == count) {
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| HarnessError(format!("Voice worker count did not reach {count}")))?
}

async fn download_and_select(
    gw: &Gateway,
    reference: &str,
    path: &str,
) -> Result<(), HarnessError> {
    assert_eq!(gw.post(path, json!({})).await?.status, 200);
    download_state(gw, reference, "ready").await?;
    select(gw, json!({"model_ref":reference})).await
}

#[tokio::test]
async fn voice_providers_use_selected_credentials_and_wire_format() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let stub = Stub::start().await?;
    let s = stub.scenario("VOICE-PROVIDERS").await?;
    let gw = &s.gw;
    let default = gw.get(SETTINGS).await?.data()["selected"].clone();
    let audio = wav(1000, 1600);
    for (reference, path) in [
        (OPENAI, "/v1/audio/transcriptions"),
        ("google/gemini-transcribe-1", "/v1beta/interactions"),
        ("xai/grok-voice-transcribe-2.0", "/v1/stt"),
    ] {
        register(gw, reference, KEY).await?;
        assert_eq!(
            transcription(gw, audio.clone()).await?["data"]["text"],
            "spoken"
        );
        let (_, id) = reference.split_once('/').unwrap();
        {
            let call = stub.state.calls.lock().unwrap().pop().unwrap();
            assert_eq!(call.path, path);
            if reference.starts_with("google/") {
                assert_eq!(call.headers["x-goog-api-key"], KEY);
                assert_eq!(
                    call.json,
                    json!({"model":id,"store":false,"input":[
                        {"type":"audio","data":STANDARD.encode(&audio),"mime_type":"audio/wav"}
                    ]})
                );
            } else {
                assert_eq!(
                    call.headers["authorization"].to_str().unwrap(),
                    format!("Bearer {KEY}")
                );
                let parts = call
                    .parts
                    .iter()
                    .map(|part| part.0.as_str())
                    .collect::<Vec<_>>();
                assert_eq!(call.parts[0].3.as_ref(), id.as_bytes());
                if reference == OPENAI {
                    assert_eq!(parts, ["model", "response_format", "file"]);
                    assert_eq!(call.parts[1].3.as_ref(), b"json");
                } else {
                    assert_eq!(parts, ["model", "file"]);
                }
                let file = call.parts.last().unwrap();
                assert_eq!(file.1.as_deref(), Some("speech.wav"));
                assert_eq!(file.2.as_deref(), Some("audio/wav"));
                assert_eq!(file.3.as_ref(), audio.as_slice());
            }
        }
        stub.state.status.store(1, SeqCst);
        assert_eq!(
            transcription(gw, audio.clone()).await?["error"]["code"],
            "voice_key_rejected"
        );
        stub.state.status.store(0, SeqCst);
        assert_eq!(gw.get(SETTINGS).await?.data()["selected"], reference);
        let path = format!("{SETTINGS}/registered/{}", reference.replace('/', "%2F"));
        let removed = gw.delete(&path).await?;
        assert_eq!(removed.status, 200);
        assert_eq!(removed.data()["selected"], default);
        assert_eq!(removed.data()["is_default"], true);
    }
    let credential_id = register(gw, OPENAI, KEY).await?;
    assert_eq!(
        gw.delete(&format!("/credentials/{credential_id}"))
            .await?
            .status,
        200
    );
    assert_eq!(gw.get(SETTINGS).await?.data()["registered"], json!([]));
    register(gw, OPENAI, "voice-provider-replacement-key").await?;
    assert_eq!(
        gw.get(SETTINGS).await?.data()["registered"],
        json!([OPENAI])
    );
    select(gw, json!({"enabled":false})).await?;
    assert_eq!(
        gw.delete("/settings/voice/registered/openai%2Fgpt-transcribe")
            .await?
            .status,
        200
    );
    assert_eq!(gw.get(SETTINGS).await?.data()["enabled"], false);
    assert_eq!(
        transcription(gw, audio).await?["error"]["code"],
        "voice_off"
    );
    s.finish().await
}

#[tokio::test]
async fn voice_custom_key_is_scoped_and_deleted() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let stub = Stub::start().await?;
    let custom = Stub::start().await?;
    let s = stub.scenario("VOICE-CUSTOM").await?;
    let gw = &s.gw;
    let key = "voice-custom-stub-key";
    for api_key in [None, Some(key)] {
        let added = gw.post("/settings/voice/custom", json!({
            "display_name":"Custom voice","api_base_url":custom.base,"model_id":"custom","api_key":api_key
        })).await?;
        assert_eq!(added.status, 200);
        assert!(!added.text.contains(key));
        let reference = added.data()["registered"][0].as_str().unwrap();
        select(gw, json!({"model_ref":reference})).await?;
        assert!(!gw.get(SETTINGS).await?.text.contains(key));
        assert_eq!(
            transcription(gw, wav(1000, 1600)).await?["data"]["text"],
            "spoken"
        );
        let call = custom.state.calls.lock().unwrap().pop().unwrap();
        let auth = call
            .headers
            .get("authorization")
            .map(|value| value.to_str().unwrap());
        assert_eq!(auth, api_key.map(|key| format!("Bearer {key}")).as_deref());
        assert!(stub.state.calls.lock().unwrap().is_empty());
        let store = s.sandbox.data.join("auth/credential-store.json");
        if api_key.is_some() {
            assert!(std::fs::read_to_string(&store)?.contains(key));
        }
        let path = format!("{SETTINGS}/registered/{}", reference.replace('/', "%2F"));
        let removed = gw.delete(&path).await?;
        assert_eq!(removed.status, 200);
        assert_eq!(removed.data()["registered"], json!([]));
        assert!(
            !removed.data()["models"]
                .as_array()
                .unwrap()
                .iter()
                .any(|model| model["model_ref"] == reference)
        );
        if api_key.is_some() && store.exists() {
            assert!(!std::fs::read_to_string(&store)?.contains(key));
        }
    }
    s.finish().await
}

mod requires_e2e_fixtures {
    use super::*;

    #[tokio::test]
    async fn voice_local_download_and_silence() -> Result<(), HarnessError> {
        butler_e2e::gate!();
        let stub = Stub::start().await?;
        let s = stub.scenario("VOICE-LOCAL").await?;
        let gw = &s.gw;
        let settings = gw.get(SETTINGS).await?;
        let reference = settings.data()["selected"].as_str().unwrap();
        let path = format!("{SETTINGS}/downloads/{}", reference.replace('/', "%2F"));
        let missing = transcription(gw, wav(1000, 1600)).await?;
        assert_eq!(missing["error"]["code"], "voice_model_missing");
        assert_eq!(gw.post(&path, json!({})).await?.status, 200);
        download_state(gw, reference, "failed").await?;
        stub.state.download.store(1, SeqCst);
        download_and_select(gw, reference, &path).await?;
        assert!(stub.state.ranges.load(SeqCst) > 0);
        let pid = s.agent.pid().unwrap();
        let pending = tokio::spawn({
            let gw = gw.clone();
            async move { transcription(&gw, wav(1000, 1600)).await }
        });
        wait_for_voice_children(pid, 1).await?;
        assert_eq!(
            transcription(gw, wav(1000, 1600)).await?["error"]["code"],
            "voice_busy"
        );
        pending.abort();
        wait_for_voice_children(pid, 0).await?;
        let index = LOCAL_VOICE_MODELS
            .iter()
            .position(|model| model.model_ref == reference)
            .unwrap();
        let text_path = s
            .sandbox
            .data
            .join("cache/models/ggerganov/whisper.cpp")
            .join(format!("{}.txt", FILES[index]));
        std::fs::write(&text_path, "spoken")?;
        assert_eq!(
            transcription(gw, wav(1000, 48_000)).await?["data"]["text"],
            "spoken 96000"
        );
        assert!(private_children(pid, WORKER)?.is_none_or(|children| children.is_empty()));
        std::fs::remove_file(text_path)?;
        let deleted = gw.delete(&path).await?;
        assert_eq!(deleted.status, 200);
        assert_eq!(deleted.data()["is_default"], true);
        download_state(gw, reference, "missing").await?;

        register(gw, OPENAI, KEY).await?;
        assert_eq!(transcription(gw, wav(0, 1600)).await?["data"]["text"], "");
        assert!(stub.state.calls.lock().unwrap().is_empty());
        s.finish().await
    }

    #[tokio::test]
    async fn voice_worker_stops_with_its_agent() -> Result<(), HarnessError> {
        butler_e2e::gate!();
        let stub = Stub::start().await?;
        let mut s = stub.scenario("VOICE-WORKER-OWNER").await?;
        let gw = s.gw.clone();
        let settings = gw.get(SETTINGS).await?;
        let reference = settings.data()["selected"].as_str().unwrap();
        let path = format!("{SETTINGS}/downloads/{}", reference.replace('/', "%2F"));
        stub.state.download.store(1, SeqCst);
        download_and_select(&gw, reference, &path).await?;
        let pid = s.agent.pid().unwrap();
        let pending = tokio::spawn(async move { transcription(&gw, wav(1000, 1600)).await });
        wait_for_voice_children(pid, 1).await?;
        let worker = private_children(pid, WORKER)?.unwrap()[0];
        s.agent.kill9()?;
        tokio::time::timeout(Duration::from_secs(15), async {
            while liveness(worker) != Liveness::Gone {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .map_err(|_| HarnessError(format!("Voice worker {worker} survived its agent")))?;
        pending.abort();
        s.finish().await
    }
}
