//! Validate model identities and evidence, without interpreting content.
use super::{PatternError, types::*};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
struct Update {
    pattern_id: Option<String>,
    title: String,
    intent: String,
    window: Window,
    evidence_ids: Vec<String>,
}
#[derive(Default)]
pub(super) struct MergeCount {
    pub created: u64,
    pub updated: u64,
    pub dropped: u64,
}

pub(super) fn reply(raw: &str, key: &str) -> Result<Vec<Value>, PatternError> {
    let start = raw.find('{').ok_or(PatternError::InvalidReply)?;
    let end = raw.rfind('}').ok_or(PatternError::InvalidReply)?;
    let json = raw.get(start..=end).ok_or(PatternError::InvalidReply)?;
    let value: Value = serde_json::from_str(json).map_err(|_| PatternError::InvalidReply)?;
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .ok_or(PatternError::InvalidReply)
}

pub(super) fn merge(
    store: &mut PatternStore,
    page: &[PatternEvent],
    updates: Vec<Value>,
    now: DateTime<Utc>,
) -> MergeCount {
    let events: HashMap<_, _> = page.iter().map(|e| (e.id.as_str(), e.created_at)).collect();
    let mut used = HashSet::new();
    let mut count = MergeCount::default();
    for value in updates {
        let Ok(update) = serde_json::from_value::<Update>(value) else {
            count.dropped += 1;
            continue;
        };
        if !valid_window(&update.window)
            || update.title.trim().is_empty()
            || update.intent.trim().is_empty()
            || update
                .pattern_id
                .as_ref()
                .is_some_and(|id| !store.patterns.iter().any(|p| &p.id == id))
        {
            count.dropped += 1;
            continue;
        }
        let cited: Vec<_> = update
            .evidence_ids
            .iter()
            .filter_map(|id| {
                events
                    .get(id.as_str())
                    .filter(|_| used.insert(id.clone()))
                    .copied()
            })
            .collect();
        let (Some(first), Some(last)) = (cited.iter().min(), cited.iter().max()) else {
            count.dropped += 1;
            continue;
        };
        if let Some(pattern) = store
            .patterns
            .iter_mut()
            .find(|p| Some(&p.id) == update.pattern_id.as_ref())
        {
            pattern.title = update.title;
            pattern.intent = update.intent;
            pattern.window = update.window;
            pattern.evidence.count += cited.len() as u64;
            pattern.evidence.first_at = pattern.evidence.first_at.min(*first);
            pattern.evidence.last_at = pattern.evidence.last_at.max(*last);
            pattern.updated_at = now;
            count.updated += 1;
        } else {
            store.patterns.push(Pattern {
                id: format!("pat_{}", uuid::Uuid::new_v4()),
                title: update.title,
                intent: update.intent,
                window: update.window,
                evidence: Evidence {
                    count: cited.len() as u64,
                    first_at: *first,
                    last_at: *last,
                },
                created_at: now,
                updated_at: now,
                proposed_at: None,
            });
            count.created += 1;
        }
    }
    count
}

fn valid_window(window: &Window) -> bool {
    !window.days.is_empty()
        && window.days.iter().all(|d| {
            matches!(
                d.as_str(),
                "mon" | "tue" | "wed" | "thu" | "fri" | "sat" | "sun"
            )
        })
        && valid_time(&window.start)
        && valid_time(&window.end)
}
pub(super) fn valid_time(time: &str) -> bool {
    let [h1, h2, b':', m1, m2] = time.as_bytes() else {
        return false;
    };
    matches!(h1, b'0'..=b'2')
        && h2.is_ascii_digit()
        && (*h1 != b'2' || *h2 <= b'3')
        && matches!(m1, b'0'..=b'5')
        && m2.is_ascii_digit()
}
#[derive(Deserialize)]
struct Proposal {
    kind: String,
    #[serde(default)]
    pattern_id: Option<String>,
    message: String,
    title: String,
    action: ProposedAction,
    #[serde(default)]
    topic: String,
    #[serde(default)]
    route: Option<Route>,
    #[serde(default)]
    research_brief: Option<ResearchBrief>,
    #[serde(default)]
    lens: String,
    #[serde(default)]
    evidence: Vec<Value>,
    #[serde(default)]
    related_existing: Vec<Value>,
    #[serde(default)]
    what_is_new: String,
}
#[derive(Deserialize)]
struct ProposedAction {
    title: String,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    schedule: Option<Schedule>,
}

/// Hard bound per night; the prompt asks for the level's count.
const MAX_CANDIDATES: usize = 3;
/// Each research candidate becomes a background job, so it has its own bound.
fn research_limit(level: &str) -> usize {
    if level == "often" { 2 } else { 1 }
}

struct Shape {
    key: String,
    prompt: String,
    schedule: Option<Schedule>,
    evidence: Option<Evidence>,
    research_brief: Option<ResearchBrief>,
}

fn shape(store: &PatternStore, used: &mut HashSet<String>, p: &Proposal) -> Option<Shape> {
    let mut shape = Shape {
        key: String::new(),
        prompt: String::new(),
        schedule: None,
        evidence: None,
        research_brief: None,
    };
    match p.kind.as_str() {
        "schedule" => {
            let pattern = store.patterns.iter().find(|pattern| {
                Some(&pattern.id) == p.pattern_id.as_ref() && pattern.proposed_at.is_none()
            })?;
            let schedule = p.action.schedule.as_ref()?;
            if p.action.prompt.trim().is_empty()
                || !matches!(schedule.r#type.as_str(), "daily" | "weekdays")
                || !valid_time(&schedule.time)
                || !used.insert(pattern.id.clone())
            {
                return None;
            }
            shape.key = pattern.id.clone();
            shape.prompt = p.action.prompt.clone();
            shape.schedule = Some(schedule.clone());
            shape.evidence = Some(pattern.evidence.clone());
            return Some(shape);
        }
        "once" | "check_in" | "resume_project" if !p.action.prompt.trim().is_empty() => {
            shape.prompt = p.action.prompt.clone();
        }
        "research" => {
            let brief = p.research_brief.as_ref()?;
            if brief.brief.trim().is_empty() || brief.returns.trim().is_empty() {
                return None;
            }
            shape.research_brief = Some(brief.clone());
        }
        _ => return None,
    }
    shape.key = format!("{}_{}", p.kind, uuid::Uuid::new_v4());
    Some(shape)
}

/// Valid candidates (at most three), each with the item the reviewer reads.
pub(super) fn candidates(
    store: &PatternStore,
    values: Vec<Value>,
    level: &str,
    research_enabled: bool,
    places: &super::route::Places,
) -> Vec<(Candidate, Value)> {
    let mut candidates = Vec::new();
    let mut used = HashSet::new();
    let mut research = 0;
    for value in values {
        let Ok(p) = serde_json::from_value::<Proposal>(value) else {
            continue;
        };
        if (!research_enabled && p.kind == "research")
            || p.message.trim().is_empty()
            || p.title.trim().is_empty()
            || p.topic.trim().is_empty()
            || p.action.title.trim().is_empty()
        {
            continue;
        }
        let Some(shape) = shape(store, &mut used, &p) else {
            continue;
        };
        if shape.research_brief.is_some() {
            if research == research_limit(level) {
                continue;
            }
            research += 1;
        }
        let route = places.resolve(p.route);
        let item = json!({"id":shape.key,"kind":p.kind,"lens":p.lens,"topic":p.topic,
            "route":route,"message":p.message,"title":p.title,
            "action":{"title":p.action.title,"prompt":shape.prompt,"schedule":shape.schedule},
            "research_brief":shape.research_brief,"evidence":p.evidence,
            "related_existing":p.related_existing,"what_is_new":p.what_is_new});
        candidates.push((
            Candidate {
                pattern_id: shape.key,
                state: "pending".into(),
                title: p.title,
                message: p.message,
                topic: p.topic,
                route,
                action: Action {
                    kind: p.kind,
                    title: p.action.title,
                    prompt: shape.prompt,
                    schedule: shape.schedule,
                    deliver_to: "chats".into(),
                    research_brief: shape.research_brief,
                },
                evidence: shape.evidence,
            },
            item,
        ));
        if candidates.len() == MAX_CANDIDATES {
            break;
        }
    }
    candidates
}

/// Publishes the kept candidates as this run's bundle.
pub(super) fn bundle(
    store: &mut PatternStore,
    candidates: Vec<Candidate>,
    run_id: &str,
    level: &str,
    now: DateTime<Utc>,
) -> Option<String> {
    if candidates.is_empty() || store.bundles.iter().any(|b| b.run_id == run_id) {
        return None;
    }
    for candidate in &candidates {
        if candidate.action.kind == "schedule"
            && let Some(pattern) = store
                .patterns
                .iter_mut()
                .find(|p| p.id == candidate.pattern_id)
        {
            pattern.proposed_at = Some(now);
        }
    }
    let id = format!("bundle_{run_id}");
    store.bundles.push(Bundle {
        id: id.clone(),
        run_id: run_id.into(),
        created_at: now,
        level: level.into(),
        candidates,
    });
    if store.bundles.len() > 30 {
        store.bundles.drain(..store.bundles.len() - 30);
    }
    Some(id)
}
