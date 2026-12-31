use serde_json::{Value, json};

use super::GuidedTools;
use butler_core::json::JsonDocument;
use butler_core::tool_protocol::ToolName;
use butler_turn::btcc::{
    AccessDecision, GrantUse, GuidedInvocation, ModelRoundToolCall, ToolExecutionError, TurnTaint,
    outside_request_is_long, web_read_carries_data, web_search_carries_data,
};

const READ_URLS: &str =
    "Read the useful results with web_read {url}; read different pages in one round.";

pub(super) fn supports(name: &str) -> bool {
    matches!(
        ToolName::parse(name),
        Some(ToolName::WebSearch | ToolName::WebRead | ToolName::BrowserRead)
    )
}

pub(super) async fn execute(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    execute_mode(owner, invocation, call, call_id, false).await
}

pub(in crate::host::guided::tools) async fn execute_executor(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    call_id: &str,
) -> Result<JsonDocument, ToolExecutionError> {
    execute_mode(owner, invocation, call, call_id, true).await
}

async fn execute_mode(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    call_id: &str,
    executor: bool,
) -> Result<JsonDocument, ToolExecutionError> {
    let mut arguments = Value::Object(call.arguments.clone());
    let (live, seen) =
        match read_page(owner, &invocation, call, call_id, &mut arguments, executor).await? {
            Ok(Some((page, seen))) => (Some(page), seen),
            Ok(None) => (None, Value::Null),
            Err(result) => return super::encoded(&result),
        };
    let reader = ModelRoundToolCall {
        name: if call.name == ToolName::BrowserRead {
            ToolName::WebRead.as_str().into()
        } else {
            call.name.clone()
        },
        ..call.clone()
    };
    let call = &reader;
    if arguments["tab"]
        .as_str()
        .is_some_and(|tab| !tab.trim().is_empty())
        && let Some(page) = &live
    {
        arguments["url"] = Value::String(page.final_url.clone());
    }
    let approved =
        match authorize(owner, call, call_id, &arguments, live.is_some(), executor).await? {
            super::file_observation::Gate::Pending(result) => return super::encoded(&result),
            super::file_observation::Gate::Allowed(reference) => reference,
        };
    let fetched = live.is_none();
    let tab = live.as_ref().map(|page| page.tab.clone());
    let mut result = fetch(owner, invocation, call, &arguments, live, executor).await;
    if let Some(tab) = tab {
        result["tab"] = json!(tab);
        if !seen.is_null() {
            result["seen_by_user"] = seen;
        }
    }
    if call.name == ToolName::WebSearch
        && result["results"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
    {
        result["next"] = Value::String(READ_URLS.into());
    }
    settle(owner, approved, &result).await?;
    // Search results are the turn's provenance by their ids (the web session
    // keeps both). A page read once is requested again with nothing new, so
    // its later chunks and where it landed are found too.
    // Tab matching ignores URL fragments, so only the tab's own URL is recorded.
    if call.name == ToolName::WebRead && result["ok"] == true {
        if fetched && let Some(requested) = arguments["url"].as_str() {
            owner.web_session.discover(requested);
        }
        if let Some(source) = result["source_url"].as_str() {
            owner.web_session.discover(source);
            super::super::answer_blocks::remember_source(owner, call_id, source).await?;
        }
    }
    super::encoded(&result)
}

async fn read_page(
    owner: &GuidedTools,
    invocation: &GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    occurrence: &str,
    arguments: &mut Value,
    executor: bool,
) -> Result<Result<Option<(butler_runtime::web_access::LivePage, Value)>, Value>, ToolExecutionError>
{
    if call.name != ToolName::WebRead && call.name != ToolName::BrowserRead {
        return Ok(Ok(None));
    }
    if call.name == ToolName::BrowserRead && arguments["tab"].as_str().is_none() {
        return Ok(Err(
            json!({"status":"not_dispatched","reason":"tab_required","recovery":"Read a page by URL with web_read; browser_read reads a tab you opened to operate."}),
        ));
    }
    super::super::browser::live_page(owner, invocation, arguments, call, occurrence, executor).await
}

/// URLs explicitly supplied by the user are trusted only for this turn.
pub(in crate::host::guided::tools) fn web_provenance(
    message: &str,
) -> std::collections::HashSet<String> {
    message
        .split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '(' | ')'))
        .filter(|part| {
            url::Url::parse(part).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
        })
        .take(512)
        .map(str::to_owned)
        .collect()
}

async fn settle(
    owner: &GuidedTools,
    reference: Option<String>,
    result: &Value,
) -> Result<(), ToolExecutionError> {
    if let Some(request_ref) = reference {
        owner
            .authority
            .record_outcome(butler_turn::btcc::AuthorityOutcomeInput {
                request_ref,
                owner_session_id: owner.binding.owner_session_id.clone(),
                source_work_id: String::new(),
                status: if result["ok"] == true {
                    "applied"
                } else {
                    "failed"
                }
                .into(),
                receipt: None,
            })
            .await
            .map_err(|e| ToolExecutionError::Integrity(e.into()))?;
        *owner.authority_consumed.lock() = true;
    }
    Ok(())
}

async fn fetch(
    owner: &GuidedTools,
    invocation: GuidedInvocation<'_>,
    call: &ModelRoundToolCall,
    arguments: &Value,
    mut live: Option<butler_runtime::web_access::LivePage>,
    executor: bool,
) -> Value {
    if executor && let Some(live) = live.take() {
        return owner
            .web_session
            .browse_read(arguments, live, invocation.cancellation)
            .await
            .unwrap_or_else(|error| json!({"ok":false,"error":{"code":error.code()}}));
    }
    if call.name == ToolName::WebSearch {
        if owner.taint() == TurnTaint::ConnectorEvent {
            owner.web_session.plan_from_query();
        }
        owner
            .web_session
            .web_search(arguments, invocation.cancellation)
            .await
    } else {
        // A turn that may open tabs is sent to one for a page the reader
        // could not show in full.
        let browsing = owner.browser_available();
        let read =
            owner
                .web_session
                .web_read_from(arguments, live, browsing, invocation.cancellation);
        if owner
            .schedule_run()
            .and_then(|run| run.browser)
            .is_some_and(|browser| browser.headless)
        {
            butler_runtime::browser::HEADLESS_READER
                .scope((), read)
                .await
        } else {
            read.await
        }
    }
    .unwrap_or_else(
        |error| json!({"ok":false,"error":{"code":error.code(),"message":error.message()}}),
    )
}

/// The query with its site limits, written as search operators: everything a search sends.
pub(super) fn search_text(arguments: &Value) -> String {
    let mut text = arguments["query"].as_str().unwrap_or("").to_owned();
    for (key, operator) in [
        ("allowed_domains", " site:"),
        ("blocked_domains", " -site:"),
    ] {
        for domain in arguments[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            text.push_str(operator);
            text.push_str(domain);
        }
    }
    text
}

fn carries_data(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    arguments: &Value,
    open_tab: bool,
) -> bool {
    let begun_outside = owner.taint() == TurnTaint::ConnectorEvent;
    if call.name == ToolName::WebSearch {
        if !begun_outside {
            return web_search_carries_data(arguments["query"].as_str().unwrap_or(""));
        }
        let text = search_text(arguments);
        return web_search_carries_data(&text) || outside_request_is_long(&text);
    }

    let target = arguments["url"].as_str().unwrap_or("");
    // A page already open in a tab is read there; no request leaves.
    let discovered = open_tab || owner.web_session.discovered(target);
    web_read_carries_data(target, discovered)
        || (begun_outside && !discovered && outside_request_is_long(target))
}

async fn authorize(
    owner: &GuidedTools,
    call: &ModelRoundToolCall,
    call_id: &str,
    arguments: &Value,
    open_tab: bool,
    executor: bool,
) -> Result<super::file_observation::Gate, ToolExecutionError> {
    if call.name != ToolName::WebSearch && !open_tab {
        let url = arguments["url"].as_str().unwrap_or("");
        owner.find_handed_in(url).await?;
    }
    let carries_data = carries_data(owner, call, arguments, open_tab);
    let decision = super::super::access::for_kind(
        owner,
        butler_turn::btcc::CapabilityKind::WebRequest { carries_data },
    );
    if matches!(decision, butler_turn::btcc::AccessDecision::Deny(_)) {
        return Ok(super::file_observation::Gate::Pending(
            json!({"ok":false,"error":{
                "code":"web_request_blocked_after_external_content",
                "message":"This read-only turn read outside content, so it cannot send a request that may carry it.",
                "recoverable":true,
                "next_action":"Continue without this request.",
            }}),
        ));
    }
    if matches!(decision, butler_turn::btcc::AccessDecision::Ask(_))
        || super::super::access::resumes(owner, call_id)
    {
        if executor {
            return Ok(super::file_observation::Gate::Pending(
                super::super::browser::handoff(arguments, "approval_required"),
            ));
        }
        super::file_observation::gate(
            owner,
            call,
            call_id,
            arguments,
            None,
            None,
            decision == AccessDecision::Ask(GrantUse::ThisTurn),
        )
        .await
    } else {
        Ok(super::file_observation::Gate::Allowed(None))
    }
}
