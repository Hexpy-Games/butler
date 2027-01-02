//! Local client for the App schedule service, shared by CLI and chat tools.

use std::{path::Path, time::Duration};

use http::Method;
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use crate::host::app::self_api::SelfApi;
use crate::host::{ActiveAppEndpoint, service::configuration::AppServiceConfiguration};

#[derive(Debug)]
pub(crate) struct ScheduleError {
    code: String,
    message: String,
}

impl ScheduleError {
    pub(crate) fn code(&self) -> &str {
        &self.code
    }
    pub(crate) fn message(&self) -> &str {
        &self.message
    }
}

const TIMEOUT: Duration = Duration::from_secs(30);

pub(crate) enum ScheduleClient {
    Tcp {
        base_url: String,
        token: std::sync::Arc<str>,
        http: butler_log::http::Client,
    },
    InProcess(ActiveAppEndpoint),
}

impl ScheduleClient {
    pub(crate) fn active(endpoint: &ActiveAppEndpoint) -> Result<Self, ScheduleError> {
        let snapshot = endpoint.snapshot().ok_or_else(unavailable)?;
        snapshot.local_auth.token().ok_or_else(unavailable)?;
        Ok(Self::InProcess(endpoint.clone()))
    }

    pub(crate) fn local(data_root: &Path) -> Result<Self, ScheduleError> {
        let app = AppServiceConfiguration::capture(data_root);
        let token = app
            .gateway_config()
            .local_auth
            .token()
            .ok_or_else(unavailable)?;
        Self::new(format!("http://127.0.0.1:{}", app.port), token)
    }

    fn new(base_url: String, token: std::sync::Arc<str>) -> Result<Self, ScheduleError> {
        Ok(Self::Tcp {
            base_url,
            token,
            http: butler_log::http::loopback()
                .timeout(TIMEOUT)
                .redirect(butler_log::http::RedirectPolicy::none())
                .build()
                .map_err(|_| unavailable())?,
        })
    }

    pub(crate) async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, ScheduleError> {
        let (status, bytes) = match self {
            Self::Tcp {
                base_url,
                token,
                http,
            } => {
                let mut request = http
                    .request(method, format!("{base_url}{path}"))
                    .bearer_auth(token);
                if let Some(body) = body {
                    request = request.json(&body);
                }
                let response = request.send().await.map_err(|_| unavailable())?;
                let status = response.status();
                (status, response.bytes().await.map_err(|_| unavailable())?)
            }
            Self::InProcess(endpoint) => {
                let response = SelfApi::new(endpoint)
                    .request(
                        method,
                        path,
                        body.as_ref(),
                        None,
                        Some(Instant::now() + TIMEOUT),
                    )
                    .await
                    .map_err(|_| unavailable())?;
                let status = response.status();
                (status, response.bytes().await.map_err(|_| unavailable())?)
            }
        };
        let body: Value = serde_json::from_slice(&bytes).map_err(|_| unavailable())?;
        if !status.is_success() {
            return Err(ScheduleError {
                code: body
                    .pointer("/error/code")
                    .and_then(Value::as_str)
                    .unwrap_or("schedule_request_failed")
                    .to_owned(),
                message: body
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("Schedule request failed.")
                    .to_owned(),
            });
        }
        body.get("data").cloned().ok_or_else(unavailable)
    }

    pub(crate) async fn read(&self, id: &str) -> Result<Value, ScheduleError> {
        if !safe_id(id) {
            return Err(ScheduleError {
                code: "schedule_id_invalid".into(),
                message: "Schedule id is invalid.".into(),
            });
        }
        self.request(Method::GET, &format!("/automations/{id}"), None)
            .await
    }

    pub(crate) async fn tool(
        &self,
        name: &str,
        mut args: Map<String, Value>,
        session: &str,
        butler_started: bool,
    ) -> Result<Value, ScheduleError> {
        args.remove("butler_started");
        let id = args.get("id").and_then(Value::as_str).unwrap_or("");
        if matches!(name, "update_automation" | "delete_automation") && !safe_id(id) {
            return Err(ScheduleError {
                code: "schedule_id_invalid".into(),
                message: "Schedule id is invalid.".into(),
            });
        }
        let path = |suffix: &str| format!("/automations/{id}{suffix}");
        let data = match name {
            "create_automation" => {
                let prompt = args.get("prompt").and_then(Value::as_str).unwrap_or("");
                let kind = args
                    .get("schedule_type")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let seconds = args
                    .get("interval_minutes")
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
                    .saturating_mul(60);
                self.request(Method::POST, "/automations", Some(json!({
                    "id": args.get("id"), "title": args.get("title").and_then(Value::as_str).unwrap_or(prompt),
                    "prompt_body": prompt, "target_session_id": args.get("session_id").and_then(Value::as_str).unwrap_or(session),
                    "schedule_type": kind, "run_at": args.get("run_at"), "start_at": args.get("start_at"),
                    "interval_seconds": seconds,
                    "schedule": match kind {
                        "daily" => json!({"kind":"daily", "time":args.get("time").and_then(Value::as_str).unwrap_or("")}),
                        "weekdays" => json!({"kind":"weekly", "weekdays":[1,2,3,4,5], "time":args.get("time").and_then(Value::as_str).unwrap_or("")}),
                        _ => Value::Null,
                    },
                    "access_mode": args.get("access_mode"),
                    "browser_signin": args.get("browser_signin"),
                    "browser_payment": args.get("browser_payment"),
                    "source_session_id": session,
                    "butler_started": butler_started,
                }))).await?
            }
            "list_automations" => {
                let path = if args.get("include_deleted").and_then(Value::as_bool) == Some(true) {
                    "/automations?include_deleted=true"
                } else {
                    "/automations"
                };
                self.request(Method::GET, path, None).await?
            }
            "update_automation" => {
                let path = path("");
                args.insert("butler_started".into(), Value::Bool(butler_started));
                self.request(Method::PATCH, &path, Some(Value::Object(args)))
                    .await?
            }
            "delete_automation" => self.request(Method::DELETE, &path(""), None).await?,
            "run_due_automations" => {
                self.request(Method::POST, "/automations/dispatch-due", Some(json!({})))
                    .await?
            }
            _ => {
                return Err(ScheduleError {
                    code: "schedule_tool_unknown".into(),
                    message: "Schedule tool unavailable.".into(),
                });
            }
        };
        let mut result = data.as_object().cloned().unwrap_or_default();
        result.insert("ok".into(), Value::Bool(true));
        Ok(Value::Object(result))
    }
}

fn unavailable() -> ScheduleError {
    ScheduleError {
        code: "schedule_unavailable".into(),
        message: "Butler schedule service is unavailable.".into(),
    }
}

fn safe_id(id: &str) -> bool {
    (1..=100).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:-".contains(&byte))
}
