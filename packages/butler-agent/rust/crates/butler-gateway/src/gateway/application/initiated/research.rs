use std::{sync::LazyLock, time::Duration};

use butler_turn::btcc::{
    ExecutionControls, ScheduleBrowserOptions, ScheduleRunContext, TurnOptions, TurnRunLimits,
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use super::super::{
    AppApplication, AppBackgroundRun, AppStorageError, GatewayApplicationError, app_error, public,
    settings,
};
use super::proposal_panel;
use crate::gateway::MessageSendRequest;

const MAX_ATTEMPTS: i64 = 2;

pub(super) fn stage(
    db: &Connection,
    (id, chat): (&str, &str),
    source: &str,
    payload: &Value,
    now: &str,
) -> Result<bool, AppStorageError> {
    db.execute(
        "INSERT OR IGNORE INTO app_initiated_messages(id,chat_id,kind,source_key,text,payload_json,state,created_at)
         VALUES(?1,?2,'pattern_proposal',?3,'',?4,'researching',?5)",
        params![id, chat, source, payload.to_string(), now],
    ).map(|count| count != 0).map_err(AppStorageError::sqlite)
}

impl AppApplication {
    pub(super) async fn resume_research(&self) -> Result<(), GatewayApplicationError> {
        if self.dependencies.service_shutdown.is_cancelled() {
            return Ok(());
        }
        let claims = self.storage.execute(|db| {
            let mut select = db.prepare_cached(
                "SELECT source_key FROM app_initiated_messages WHERE state='researching' AND posting=0"
            ).map_err(AppStorageError::sqlite)?;
            let keys = select.query_map([], |row| row.get::<_, String>(0))
                .map_err(AppStorageError::sqlite)?
                .collect::<Result<Vec<_>, _>>().map_err(AppStorageError::sqlite)?;
            let mut claim = db.prepare_cached(
                "UPDATE app_initiated_messages SET posting=1, attempts=attempts+1
                 WHERE source_key=?1 AND state='researching' AND posting=0 RETURNING attempts,payload_json"
            ).map_err(AppStorageError::sqlite)?;
            let mut claimed = Vec::new();
            for key in keys {
                if let Some((attempts, payload)) = claim.query_row([&key], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                }).optional().map_err(AppStorageError::sqlite)? {
                    claimed.push((key, attempts, payload));
                }
            }
            Ok(claimed)
        }).await.map_err(app_error)?;
        for (source, attempts, payload) in claims {
            let app = self.clone_handle();
            tokio::spawn(async move {
                if let Err(error) = app.research_bundle(source, attempts, payload).await {
                    tracing::warn!(category = "proactive", event = "research.bundle_failed", %error);
                }
            });
        }
        Ok(())
    }

    async fn research_bundle(
        self,
        source: String,
        attempts: i64,
        payload: String,
    ) -> Result<(), GatewayApplicationError> {
        let mut payload: Value =
            serde_json::from_str(&payload).map_err(GatewayApplicationError::internal_from)?;
        let gate = self.initiated_gate().await?;
        let bundle_id = payload["panel"]["bundle_id"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let count = payload["panel"]["candidates"]
            .as_array()
            .map_or(0, Vec::len);
        let shutdown = &self.dependencies.service_shutdown;
        for index in 0..count {
            if shutdown.is_cancelled() {
                return Ok(());
            }
            let candidate = &mut payload["panel"]["candidates"][index];
            if candidate["kind"] != "research"
                || candidate["state"] != "pending"
                || !candidate["research"]["state"].is_null()
            {
                continue;
            }
            let facts = self.dependencies.settings_facts.snapshot()?;
            let settings = &facts.native_settings["proactive_settings"];
            let result = match proposal_panel::fields(candidate).brief {
                _ if attempts > MAX_ATTEMPTS => Err("attempts_exhausted"),
                _ if settings["proactive_research_enabled"] == false => Err("disabled"),
                Some((brief, returns)) => self
                    .run_research(
                        brief,
                        returns,
                        settings["proactive_research_browser"] != false,
                        &gate.language,
                    )
                    .await
                    .map_err(|_| "run_failed"),
                None => Err("missing_brief"),
            };
            if shutdown.is_cancelled() {
                return Ok(());
            }
            match result {
                Ok((body, step, sources)) => {
                    candidate["research"] = json!({"state":"done"});
                    candidate["body"] = json!(body);
                    candidate["sources"] = json!(sources);
                    candidate["action"]["prompt"] = json!(step);
                }
                Err(reason) => {
                    let pattern_id = candidate["pattern_id"].as_str().unwrap_or_default();
                    tracing::warn!(
                        category = "proactive",
                        event = "research.dropped",
                        bundle_id,
                        pattern_id,
                        reason
                    );
                    candidate["research"] = json!({"state":"failed"});
                }
            }
            let key = source.clone();
            let saved = payload.to_string();
            self.storage.execute(move |db| {
                db.execute("UPDATE app_initiated_messages SET payload_json=?2 WHERE source_key=?1 AND state='researching'", params![key,saved])
                    .map_err(AppStorageError::sqlite)
            }).await.map_err(app_error)?;
        }
        if shutdown.is_cancelled() {
            return Ok(());
        }
        self.finish_research(source, payload, &gate.language).await
    }

    async fn finish_research(
        &self,
        source: String,
        mut payload: Value,
        language: &str,
    ) -> Result<(), GatewayApplicationError> {
        let panel = &mut payload["panel"];
        proposal_panel::drop_empty_research(panel);
        let text = proposal_panel::compose_text(panel, language);
        let state = if text.is_empty() { "dropped" } else { "held" };
        self.storage.execute(move |db| {
            db.execute(
                "UPDATE app_initiated_messages SET payload_json=?2,text=?3,state=?4,posting=0 WHERE source_key=?1 AND state='researching'",
                params![source,payload.to_string(),text,state],
            ).map_err(AppStorageError::sqlite)?;
            Ok(())
        }).await.map_err(app_error)?;
        self.automation_wake.notify_one();
        Ok(())
    }

    async fn run_research(
        &self,
        brief: &str,
        returns: &str,
        browser: bool,
        language: &str,
    ) -> Result<(String, String, Vec<Value>), GatewayApplicationError> {
        let clock = &self.dependencies.identity_clock;
        let id = clock.new_uuid();
        let session_id = format!("research-{id}");
        let turn_id = format!("research-turn-{id}");
        let request = MessageSendRequest {
            access_mode: Some(json!("read_only")),
            schedule_run: Some(ScheduleRunContext {
                automation_id: String::new(),
                run_id: turn_id.clone(),
                unattended: true,
                browser: Some(ScheduleBrowserOptions {
                    signin: false,
                    payment: false,
                    headless: true,
                }),
                connector_event: false,
                delivered: false,
                exact_addresses: false,
                scheduled_at: None,
            }),
            ..Default::default()
        };
        let facts = self.dependencies.settings_facts.snapshot()?;
        let subscribers = self.subscribers.clone();
        let now = clock.now_iso();
        let mut resolution = self
            .storage
            .read({
                let now = now.clone();
                move |db| {
                    settings::resolve_for_message_send(
                        db,
                        &subscribers,
                        "general",
                        (&request, crate::gateway::InputOrigin::System),
                        &facts,
                        &now,
                    )
                    .map(|controls| controls.resolution)
                }
            })
            .await
            .map_err(app_error)?;
        resolution.plan_mode = false;
        resolution.turn_options = Some(TurnOptions {
            memory: false,
            tools: Some(allowlist(browser)),
            limits: Some(TurnRunLimits {
                max_model_requests: 20,
                max_tool_rounds: 20,
                max_elapsed_ms: 900_000,
            }),
        });
        let controls = ExecutionControls::create(&turn_id, &session_id, resolution, &now)
            .map_err(GatewayApplicationError::internal_from)?;
        let result = self
            .dependencies
            .subsessions
            .run_background(AppBackgroundRun {
                session_id,
                turn_id,
                prompt: prompt(brief, returns, language),
                controls,
                hard_deadline: Duration::from_mins(17),
            })
            .await?;
        reply(&result.text)
            .ok_or_else(|| public(422, "research_no_findings", "No research findings."))
    }
}

fn allowlist(browser: bool) -> Vec<String> {
    let mut names = vec!["web_search", "web_read"];
    if browser {
        names.extend([
            "browser_open",
            "browser_read",
            "browser_observe",
            "browser_tabs",
            "browser_close",
        ]);
    }
    names.into_iter().map(str::to_owned).collect()
}

fn prompt(brief: &str, returns: &str, language: &str) -> String {
    format!(
        "{brief}\n\nRequested findings: {returns}\n\nSearch with general terms and public names only: authors, titles, games, brands, public programs and public figures are fine; never put a private person's name, a private company or shop name, contact details, or an address more precise than a province or city into a search. Do not stop to ask anything. Skip anything needing sign-in, payment, forms or messages. Write in {language}. Give one summary line, then a Markdown list with one fact per line, the date or deadline when stated, and a Markdown link to its source. End with one short question offering the single most useful next step Butler can do for the user with these findings, named concretely (for example helping prepare an application before its deadline, or comparing where to buy and at what price). Then write a last line starting with `NEXT: ` followed by that step as a self-contained instruction for Butler, naming the items, dates and links it needs; Butler runs it only if the user agrees, so do not start it now. Reply exactly NO_FINDINGS if you find nothing reliable."
    )
}

/// Findings ending in the offer question, and the step Butler runs on accept (the last `NEXT:` line).
fn reply(text: &str) -> Option<(String, String, Vec<Value>)> {
    let (body, next) = text.trim().rsplit_once("\nNEXT:")?;
    let (body, next) = (body.trim(), next.trim());
    let sources = sources(body);
    (!body.is_empty() && !next.is_empty() && !sources.is_empty())
        .then(|| (body.to_owned(), next.to_owned(), sources))
}

#[expect(
    clippy::expect_used,
    reason = "the linked-findings E2E exercises this constant Markdown link pattern"
)]
fn sources(text: &str) -> Vec<Value> {
    static LINK: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\[([^\]\n]+)\]\((https?://[^\s)]+)\)")
            .expect("valid Markdown link pattern")
    });
    LINK.captures_iter(text)
        .filter_map(|link| {
            let url = &link[2];
            url::Url::parse(url).ok()?;
            Some(json!({"title": &link[1], "url": url}))
        })
        .collect()
}
