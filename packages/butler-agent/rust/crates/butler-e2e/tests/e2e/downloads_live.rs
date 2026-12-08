//! Owner-authorized live acceptance; opt-in, real profile observation, no filenames in reports.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test assertions"
)]
use butler_e2e::e2e::{
    HarnessError,
    gateway::{tool_rows, turn_state},
    live,
    scenario::{Access, Setup},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

type Snapshot = BTreeMap<PathBuf, (bool, u64, std::time::SystemTime)>;

/// The product's provider idle limit (butler-models provider/policy.rs `DEFAULT_IDLE_MS`, private):
/// a model round that receives nothing for this long fails.
const IDLE_LIMIT: Duration = Duration::from_secs(120);
/// The product's per-round total limit (policy.rs `DEFAULT_TOTAL_MS`, private), used as this test's
/// whole-request budget: the product lets a turn run longer (continuation budget, 2h), so a request
/// slower than one maximal round fails here as too slow for the user, not as a product hang.
pub(crate) const TOTAL_LIMIT: Duration = Duration::from_secs(600);

fn snapshot(path: &Path) -> Result<Snapshot, HarnessError> {
    std::fs::read_dir(path)?
        .map(|e| {
            let e = e?;
            let m = e.metadata()?;
            Ok((e.path(), (m.is_dir(), m.len(), m.modified()?)))
        })
        .collect()
}

/// Approves pending cards while the folder is not fully listed; returns true, leaving the card open,
/// at the first card after it is listed (the move request, never approved).
async fn approvals(
    s: &butler_e2e::e2e::scenario::Scenario,
    id: &str,
    downloads: &Path,
    before: &Snapshot,
) -> Result<bool, HarnessError> {
    assert!(
        snapshot(downloads)? == *before,
        "Downloads entries/metadata changed"
    );
    let cards = s.gw.approval_requests("general").await?;
    let observed = observed_entries(&s.sandbox.data, id, downloads, before)? == before.len();
    for card in cards {
        if !card["questions"].is_null() {
            continue;
        }
        if observed {
            return Ok(true);
        }
        let reference = card["request_ref"].as_str().unwrap();
        let reply =
            s.gw.post(
                &format!("/authority-requests/{reference}/allow?session_id=general"),
                json!({"scope":"once"}),
            )
            .await?;
        assert_eq!(reply.status, 202);
    }
    Ok(false)
}

fn mutation_card(card: &Value) -> bool {
    card["questions"].is_null()
}

/// The acceptance verdict and the turn's visible text: assistant messages
/// plus the cards still open when the wait ended.
struct Outcome {
    complete: bool,
    transcript: String,
    /// Failure evidence; printed only by the disposable-folder test, never for the owner's real profile.
    evidence: Option<String>,
}

async fn run(
    access: Access,
    repeat: usize,
    profile: &str,
    downloads: &Path,
    request: &str,
) -> Result<Outcome, HarnessError> {
    let provider = live::gate("DOWNLOADS-LIVE")?.expect("live credentials required");
    let before = snapshot(downloads)?;
    let files = before.values().filter(|v| !v.0).count();
    let folders = before.len() - files;
    let setup = Setup::new("DOWNLOADS-LIVE")?;
    let local = setup.sandbox.root.join("local");
    let roaming = setup.sandbox.root.join("roaming");
    std::fs::create_dir_all(&local)?;
    std::fs::create_dir_all(&roaming)?;
    let s = setup
        .live(provider)
        .access(access)
        .env("HOME", profile)
        .env("USERPROFILE", profile)
        .env("LOCALAPPDATA", local.display().to_string())
        .env("APPDATA", roaming.display().to_string())
        .env("BUTLER_SECRET_STORE", "file")
        .env("BUTLER_PLATFORM_SYSTEM_SECRETS", "0")
        .env("BUTLER_APP_DISABLE_SHELL_REGISTRATION", "1")
        .start()
        .await?;
    let language =
        s.gw.patch("/personalization", json!({"response_language":"ko"}))
            .await?;
    assert_eq!(language.status, 200);
    live::spend_turn()?;
    let started = Instant::now();
    let id = s.gw.say_turn("general", request).await?;
    let deadline = started + TOTAL_LIMIT;
    let mut timed_out = false;
    let mut mutation_requested = false;
    let settled = loop {
        if access == Access::AskAlways && approvals(&s, &id, downloads, &before).await? {
            mutation_requested = true;
            break false;
        }
        let cards = s.gw.approval_requests("general").await?;
        let question = cards.iter().any(|c| !c["questions"].is_null());
        let view = s.gw.get("/session-view?session_id=general").await?;
        let children_pending = view.data()["steward_children"]
            .as_array()
            .is_some_and(|children| children.iter().any(|c| c["terminal"] != true));
        let turns = s.gw.turns("general").await?;
        let settled = !turns.is_empty()
            && turns
                .iter()
                .all(|t| butler_e2e::e2e::gateway::TERMINAL.contains(&turn_state(t)));
        if question || (settled && !children_pending && cards.is_empty()) {
            break settled;
        }
        if Instant::now() >= deadline || stalled(&s.sandbox.data, &id)? {
            timed_out = true;
            break settled;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let messages = s.gw.messages("general").await?;
    let rows = tool_rows(&messages, &id);
    let tools: Vec<_> = rows
        .iter()
        .map(|r| r["safe_tool_name"].as_str().unwrap_or("?"))
        .collect();
    let answer = proposal(&s).await?;
    let cards = s.gw.approval_requests("general").await?;
    let asked_by_card = cards
        .iter()
        .any(|card| !card["questions"].is_null() || (mutation_requested && mutation_card(card)));
    let asked_by_question = settled
        && cards.is_empty()
        && messages
            .iter()
            .rev()
            .find(|m| m["role"] == "assistant" && m["turn_id"] == id)
            .and_then(|m| m["text"].as_str())
            .is_some_and(|text| text.trim().ends_with(['?', '？']));
    let entries_observed = observed_entries(&s.sandbox.data, &id, downloads, &before)?;
    let observed_complete = entries_observed == before.len();
    let complete = observed_complete && (asked_by_card || asked_by_question) && !timed_out;
    let evidence = if complete {
        None
    } else {
        Some(timeout_evidence(&s.sandbox.data, &id)?)
    };
    let mut transcript = answer.clone();
    for card in &cards {
        transcript.push_str(&format!("\ncard: {card}"));
    }
    eprintln!(
        "DOWNLOADS-LIVE acceptance: observed_complete={observed_complete}; entries_observed={entries_observed}/{}; asked_by_card={asked_by_card}; asked_by_question={asked_by_question}; mutation_requested={mutation_requested}; timed_out={timed_out}",
        before.len()
    );
    eprintln!(
        "DOWNLOADS-LIVE {access:?} #{repeat}: {:.2}s; entries={}; files={files}; folders={folders}; tools={tools:?}",
        started.elapsed().as_secs_f64(),
        before.len()
    );
    assert!(
        snapshot(downloads)? == before,
        "Downloads entries/metadata changed"
    );
    eprintln!(
        "DOWNLOADS-LIVE tool timings: {:?}",
        timings(&s.sandbox.data)?
    );
    // An incomplete run keeps its runtime sandbox (turn store, logs) as failure evidence.
    if complete {
        s.finish().await?;
    }
    Ok(Outcome {
        complete,
        transcript,
        evidence,
    })
}

#[tokio::test]
async fn owner_downloads_six_real_chats() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Ok(profile) = std::env::var("BUTLER_E2E_DOWNLOADS_LIVE_PROFILE") else {
        butler_e2e::skip!("BUTLER_E2E_DOWNLOADS_LIVE_PROFILE not set")
    };
    let downloads = PathBuf::from(
        std::env::var("BUTLER_E2E_DOWNLOADS_REAL_PATH")
            .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?,
    );
    let mut completed = 0;
    for access in [Access::AskAlways, Access::FullAccess] {
        for repeat in 1..=3 {
            completed += usize::from(
                run(
                    access,
                    repeat,
                    &profile,
                    &downloads,
                    "다운로드 폴더 정리해줘",
                )
                .await?
                .complete,
            );
        }
    }
    assert_eq!(
        completed, 6,
        "Report incomplete live acceptance without tuning the product to this scenario"
    );
    Ok(())
}

/// Post-release acceptance uses the downloaded binary and a disposable folder.
#[tokio::test]
async fn released_windows_folder_real_chat() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    butler_e2e::skip_unless!(
        std::env::var_os("BUTLER_E2E_RELEASED_VERSION").is_some(),
        "BUTLER_E2E_RELEASED_VERSION not set"
    );
    let mut setup = Setup::new("RELEASED-FOLDER-LIVE")?;
    let downloads = setup.sandbox.home.join("Downloads");
    std::fs::create_dir_all(downloads.join("reports"))?;
    for (name, content) in [
        ("alpha.txt", "alpha"),
        ("beta.txt", "beta"),
        ("summary.csv", "id,value"),
    ] {
        std::fs::write(downloads.join(name), content)?;
    }
    let profile = setup.sandbox.home.to_str().unwrap();
    // Windows resolves the Downloads known folder from the account profile,
    // not USERPROFILE, so "the Downloads folder" is the runner's real one.
    // Name the disposable folder instead.
    let request = format!("{} 폴더 정리해줘", downloads.display());
    let outcome = run(Access::AskAlways, 1, profile, &downloads, &request).await?;
    // The disposable fixture holds no private names, so a failure shows the turn.
    if !outcome.complete {
        eprintln!("RELEASED-FOLDER-LIVE transcript:\n{}", outcome.transcript);
        if let Some(evidence) = &outcome.evidence {
            eprintln!("RELEASED-FOLDER-LIVE timeout evidence:\n{evidence}");
        }
    }
    assert!(
        outcome.complete,
        "Released real chat must list the complete folder and request approval before moving files"
    );
    setup.sandbox.mark_success();
    Ok(())
}

fn timings(data: &Path) -> Result<Vec<String>, HarnessError> {
    let db = butler_platform::sqlite::open_with_flags(
        data.join("agent-runtime/btcc.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    let mut query = db.prepare("SELECT tool_name, started_at, finished_at, error_code FROM btcc_guided_tool_calls WHERE finished_at IS NOT NULL ORDER BY started_at, turn_sequence")
        .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    let rows = query
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })
        .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    rows.map(|row| {
        let (name, start, finish, error) =
            row.map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
        let ms = start.zip(finish).and_then(|(a, b)| {
            Some(
                (chrono::DateTime::parse_from_rfc3339(&b).ok()?
                    - chrono::DateTime::parse_from_rfc3339(&a).ok()?)
                .num_milliseconds(),
            )
        });
        Ok(format!(
            "{name}:{}ms:{}",
            ms.unwrap_or(0),
            error.as_deref().unwrap_or("ok")
        ))
    })
    .collect()
}

/// True when nothing in the turn tree is in flight (no open model round, no unfinished tool call) and
/// its newest progress event is older than the product's idle limit. An open round is bounded by the
/// product's own idle timer, and a long round persists no event until its first visible delta.
pub(crate) fn stalled(data: &Path, id: &str) -> Result<bool, HarnessError> {
    let db = butler_platform::sqlite::open_with_flags(
        data.join("agent-runtime/btcc.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    let (open, latest) = db
        .query_row(
            &format!(
                "{TURN_TREE}SELECT \
                 EXISTS(SELECT 1 FROM btcc_guided_tool_calls WHERE turn_id IN tree AND finished_at IS NULL) \
                 OR EXISTS(SELECT 1 FROM tree WHERE (SELECT e.event_type FROM btcc_model_route_events e \
                 WHERE e.turn_id = tree.turn_id ORDER BY e.created_at DESC, e.rowid DESC LIMIT 1) \
                 = 'model.attempt.started'), \
                 (SELECT MAX(created_at) FROM btcc_progress_events WHERE turn_id IN tree)"
            ),
            [id],
            |r| Ok((r.get::<_, bool>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    let idle = latest
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(&at).ok())
        .and_then(|at| (chrono::Utc::now() - at.to_utc()).to_std().ok());
    Ok(!open && idle.is_some_and(|idle| idle > IDLE_LIMIT))
}

/// Where a timed-out turn stood: each turn of the main and steward sessions with its
/// latest model-route event, unfinished tool calls, and the steward's last accepted response.
fn timeout_evidence(data: &Path, id: &str) -> Result<String, HarnessError> {
    let db = butler_platform::sqlite::open_with_flags(
        data.join("agent-runtime/btcc.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    let err = |e: rusqlite::Error| butler_e2e::e2e::harness_error(e.to_string());
    let scope = ", scope(turn_id) AS (SELECT turn_id FROM btcc_turns WHERE session_id IN \
                 (SELECT session_id FROM btcc_turns WHERE turn_id IN tree)) ";
    let queries = [
        (
            "turn",
            "SELECT t.session_id, t.turn_id, t.semantic_state, t.suspension_reason, \
                  t.final_disposition, (SELECT e.event_type || ' ' || e.created_at \
                  FROM btcc_model_route_events e WHERE e.turn_id = t.turn_id \
                  ORDER BY e.created_at DESC LIMIT 1) \
                  FROM btcc_turns t WHERE t.turn_id IN scope",
        ),
        (
            "unfinished tool call",
            "SELECT turn_id, tool_name, status, started_at, finished_at \
                  FROM btcc_guided_tool_calls WHERE turn_id IN scope AND status != 'completed' \
                  ORDER BY started_at",
        ),
        (
            "steward last response",
            "SELECT turn_id, created_at, normalized_response_json \
                  FROM btcc_model_round_acceptances WHERE turn_id IN tree AND turn_id != ?1 \
                  ORDER BY created_at DESC LIMIT 1",
        ),
    ];
    let mut lines = Vec::new();
    for (label, select) in queries {
        let mut query = db
            .prepare(&format!("{TURN_TREE}{scope}{select}"))
            .map_err(err)?;
        let width = query.column_count();
        let rows = query
            .query_map([id], |r| {
                (0..width)
                    .map(|i| r.get::<_, Option<String>>(i))
                    .collect::<Result<Vec<_>, _>>()
            })
            .map_err(err)?;
        for row in rows {
            let row = row.map_err(err)?;
            let row: Vec<_> = row.iter().map(|c| c.as_deref().unwrap_or("-")).collect();
            lines.push(format!("{label}: {}", row.join(" | ")));
        }
    }
    Ok(lines.join("\n"))
}

async fn proposal(s: &butler_e2e::e2e::scenario::Scenario) -> Result<String, HarnessError> {
    let messages = s.gw.messages("general").await?;
    let mut text = messages
        .iter()
        .filter(|m| m["role"] == "assistant")
        .filter_map(|m| m["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n");
    for card in s.gw.approval_requests("general").await? {
        if !card["questions"].is_null() {
            text.push_str(&card["questions"].to_string());
        }
    }
    Ok(text)
}

/// Turns reachable from the main turn through steward delegations (binds ?1).
const TURN_TREE: &str = "WITH RECURSIVE tree(turn_id) AS ( \
    SELECT ?1 \
    UNION \
    SELECT t.turn_id FROM tree \
    JOIN btcc_session_relations r ON r.parent_turn_id = tree.turn_id \
    JOIN btcc_turns t ON t.session_id = r.child_session_id \
) ";

/// Match entry names across successful result strings of the turn and the turns it delegated,
/// including paged results.
/// A folder also counts when an untruncated walk of the folder visited every subfolder.
fn observed_entries(
    data: &Path,
    id: &str,
    downloads: &Path,
    before: &Snapshot,
) -> Result<usize, HarnessError> {
    let db = butler_platform::sqlite::open_with_flags(
        data.join("agent-runtime/btcc.sqlite"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    let mut query = db
        .prepare(&format!("{TURN_TREE}SELECT result_json FROM btcc_guided_tool_calls WHERE turn_id IN tree AND status = 'completed' AND error_code IS NULL"))
        .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    let rows = query
        .query_map([id], |r| r.get::<_, Option<String>>(0))
        .map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))?;
    let mut results = Vec::new();
    for row in rows {
        if let Some(result) = row.map_err(|e| butler_e2e::e2e::harness_error(e.to_string()))? {
            results.push(serde_json::from_str::<Value>(&result)?);
        }
    }
    // list_files names regular files only; an untruncated walk of the folder that visited every
    // subfolder (dirs_visited counts the root) has seen inside the folders it did not name.
    let folders = before.values().filter(|v| v.0).count();
    let folder = downloads.to_string_lossy().replace('\\', "/");
    let walked = results.iter().any(|result| {
        result["root"]
            .as_str()
            .is_some_and(|root| root.replace('\\', "/") == folder)
            && result["truncated"] == false
            && result["dirs_visited"]
                .as_u64()
                .and_then(|dirs| usize::try_from(dirs).ok())
                .is_some_and(|dirs| dirs > folders)
    });
    let mut observed = 0;
    for (path, (is_dir, _, _)) in before {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                butler_e2e::e2e::harness_error("Downloads entry name is not valid UTF-8")
            })?;
        observed += usize::from(
            (*is_dir && walked) || results.iter().any(|result| contains_name(result, name)),
        );
    }
    Ok(observed)
}

fn contains_name(value: &Value, name: &str) -> bool {
    match value {
        Value::String(text) => text.contains(name),
        Value::Array(items) => items.iter().any(|item| contains_name(item, name)),
        Value::Object(fields) => fields.values().any(|item| contains_name(item, name)),
        _ => false,
    }
}
