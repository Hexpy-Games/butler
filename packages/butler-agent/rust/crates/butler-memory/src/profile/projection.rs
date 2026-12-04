//! The runtime profile projection: the prompt hints built from eligible
//! stable entries, and the reflective summary shown to the user.

mod about;
mod eligibility;
use std::collections::HashSet;
use std::path::Path;

use super::contracts::{
    CanonicalProfileSourceFactory, ProfileResult, ProfilingMode, ReflectiveProfileSummary,
    RuntimeProfileProjection,
};
use super::storage::{self, StoredEntry};
use super::understanding::{Layer, Sensitivity};

const MAX_HINTS: usize = 6;
const MAX_HINT_UNITS: usize = 240;

pub(super) fn read_current(
    data_root: &Path,
    sources: &dyn CanonicalProfileSourceFactory,
    now_ms: i64,
) -> ProfileResult<Option<RuntimeProfileProjection>> {
    let consent = storage::read_consent(data_root);
    if consent.mode == ProfilingMode::Off {
        return Ok(None);
    }
    let Some(stored) = storage::read_projection(data_root)? else {
        return Ok(None);
    };
    let stored = normalize(stored);
    if stored.mode != consent.mode.as_str() || stored.writer_kind.is_none() {
        return Ok(None);
    }
    if stored.writer_kind.as_deref() == Some("manual") {
        return Ok(Some(stored));
    }
    let entries = storage::stable_entries(data_root)?;
    let entries = eligibility::eligible_sources(data_root, sources, entries, consent.mode, now_ms)?;
    let stated = about::stated(data_root);
    if entries.is_empty() && stated.is_empty() {
        return Ok(None);
    }
    Ok(Some(build(
        entries,
        stated,
        consent.mode,
        Some(stored.version),
        Some(stored.updated_at),
    )))
}

pub(super) fn build_current(
    data_root: &Path,
    sources: &dyn CanonicalProfileSourceFactory,
    mode: ProfilingMode,
    now_ms: i64,
    version: f64,
    updated_at: String,
) -> ProfileResult<Option<RuntimeProfileProjection>> {
    let entries = storage::stable_entries(data_root)?;
    let entries = eligibility::eligible_sources(data_root, sources, entries, mode, now_ms)?;
    let stated = about::stated(data_root);
    if entries.is_empty() && stated.is_empty() {
        return Ok(None);
    }
    Ok(Some(build(
        entries,
        stated,
        mode,
        Some(version),
        Some(updated_at),
    )))
}

pub(super) fn correction_entries(
    data_root: &Path,
    sources: &dyn CanonicalProfileSourceFactory,
    mode: ProfilingMode,
    now_ms: i64,
) -> ProfileResult<Vec<StoredEntry>> {
    eligibility::eligible_sources(
        data_root,
        sources,
        storage::stable_entries(data_root)?,
        mode,
        now_ms,
    )
}

pub(super) fn correction_entries_in_db(
    data_root: &Path,
    sources: &dyn CanonicalProfileSourceFactory,
    db: &rusqlite::Connection,
    mode: ProfilingMode,
    now_ms: i64,
) -> ProfileResult<Vec<StoredEntry>> {
    eligibility::eligible_sources_in_db(
        data_root,
        sources,
        Some(db),
        storage::stable_entries_in_db(db)?,
        mode,
        now_ms,
    )
}

pub(super) fn normalize(mut value: RuntimeProfileProjection) -> RuntimeProfileProjection {
    value.version = if value.version.is_finite() && value.version >= 0.0 {
        value.version.floor()
    } else {
        0.0
    };
    if !matches!(value.mode.as_str(), "basic" | "deep") {
        value.mode = "basic".into();
    }
    if value.updated_at.is_empty() {
        value.updated_at = "1970-01-01T00:00:00.000Z".into();
    }
    value.how_to_answer = hints(if value.how_to_answer.is_empty() {
        &value.response_hints
    } else {
        &value.how_to_answer
    });
    value.how_to_collaborate = hints(&value.how_to_collaborate);
    value.response_hints = value.how_to_answer.clone();
    value.current_attention = hints(&value.current_attention);
    value.about_user = hints(&value.about_user);
    value.active_boundaries = hints(&value.active_boundaries);
    value.likely_failure_modes = hints(&value.likely_failure_modes);
    value.ask_before = hints(&value.ask_before);
    let fallback_cautions = [
        value.active_boundaries.clone(),
        value.likely_failure_modes.clone(),
        value.ask_before.clone(),
    ]
    .concat();
    value.caution_hints = hints(if value.caution_hints.is_empty() {
        &fallback_cautions
    } else {
        &value.caution_hints
    });
    value.writer_kind = value
        .writer_kind
        .filter(|kind| matches!(kind.as_str(), "manual" | "generated"));
    value.source_entry_ids = value.source_entry_ids.map(unique);
    value
}

fn build(
    entries: Vec<StoredEntry>,
    stated: Vec<String>,
    mode: ProfilingMode,
    version: Option<f64>,
    updated: Option<String>,
) -> RuntimeProfileProjection {
    let ids = entries.iter().map(|entry| entry.id.clone()).collect();
    let (about, entries) = about::split(entries);
    let about_user = about::lines(stated, about);
    let mut answer = Vec::new();
    let mut collaborate = Vec::new();
    let mut attention = Vec::new();
    let mut boundaries = Vec::new();
    let mut failures = Vec::new();
    let mut ask = Vec::new();
    for entry in entries {
        let understanding = entry.understanding;
        let summary = understanding.summary_text().to_owned();
        let should = understanding.butler_should;
        let should_not = understanding.butler_should_not;
        match (understanding.layer, entry.category.as_str()) {
            (Some(Layer::CurrentAttention), _) => attention.push(summary),
            (Some(Layer::NarrativeMeaning), _) => collaborate.push(summary),
            (_, "communication") => answer.extend(if should.is_empty() {
                vec![summary]
            } else {
                should
            }),
            (_, "epistemic_style") => {
                answer.extend(if should.is_empty() {
                    vec![summary]
                } else {
                    should
                });
                failures.extend(should_not);
            }
            (_, "boundaries") => {
                boundaries.push(summary.clone());
                boundaries.extend(should_not);
                if understanding.sensitivity != Some(Sensitivity::Normal) {
                    ask.push(summary);
                }
            }
            (Some(Layer::ContextualAdaptation), _) => collaborate.extend(if should.is_empty() {
                vec![summary]
            } else {
                should
            }),
            _ => {
                if entry.category == "affective_landscape" {
                    failures.push(summary.clone());
                }
                collaborate.push(summary);
            }
        }
    }
    let answer = hints(&answer);
    let boundaries = hints(&boundaries);
    let failures = hints(&failures);
    let ask = hints(&ask);
    normalize(RuntimeProfileProjection {
        version: version.unwrap_or(0.0),
        mode: mode.as_str().into(),
        updated_at: updated.unwrap_or_default(),
        how_to_answer: answer.clone(),
        how_to_collaborate: hints(&collaborate),
        response_hints: answer,
        current_attention: hints(&attention),
        about_user: hints(&about_user),
        active_boundaries: boundaries.clone(),
        likely_failure_modes: failures.clone(),
        ask_before: ask.clone(),
        caution_hints: hints(&[boundaries, failures, ask].concat()),
        writer_kind: Some("generated".into()),
        source_entry_ids: Some(ids),
    })
}

pub(super) fn render(value: &RuntimeProfileProjection) -> String {
    let mut lines=vec!["# Runtime Profile Projection".into(),String::new(),format!("- Mode: {}",value.mode),format!("- Version: {}",value.version),String::new(),"Use these as lightweight adaptation hints. Do not treat them as a raw biography or expose them as profile data.".into()];
    for (title, items) in [
        ("About the user", &value.about_user),
        ("How to answer", &value.how_to_answer),
        ("How to collaborate", &value.how_to_collaborate),
        ("Current attention", &value.current_attention),
        ("Active boundaries", &value.active_boundaries),
        ("Likely failure modes", &value.likely_failure_modes),
        ("Ask before", &value.ask_before),
    ] {
        if items.is_empty() {
            continue;
        }
        lines.push(String::new());
        lines.push(format!("## {title}"));
        lines.extend(items.iter().take(6).map(|item| format!("- {item}")));
    }
    lines.join("\n")
}

/// A reflective summary of the stable profile in the user's locale.
pub(super) fn reflective(
    data_root: &Path,
    locale: &str,
) -> ProfileResult<ReflectiveProfileSummary> {
    let consent = storage::read_consent(data_root);
    if consent.mode == ProfilingMode::Off {
        return Ok(summary(
            false,
            consent.mode,
            0,
            if locale == "ko" {
                "프로파일링이 꺼져 있어, 사용자를 장기 프로필로 해석하지 않습니다."
            } else {
                "Profiling is off, so Butler is not maintaining a long-term user profile."
            },
            vec![],
        ));
    }
    let entries = storage::stable_entries(data_root)?;
    if entries.is_empty() {
        return Ok(summary(
            true,
            consent.mode,
            0,
            if locale == "ko" {
                "아직 확정적으로 정리된 프로필 항목은 없습니다. 버틀러는 먼저 후보로 관찰하고, 명시성이나 반복성이 충분할 때만 반영합니다."
            } else {
                "No stable profile entries have been consolidated yet. Butler keeps observations as candidates first and only promotes them when evidence is sufficient."
            },
            vec![],
        ));
    }
    let count = entries.len();
    let bullets = reflective_bullets(&entries, locale);
    Ok(summary(
        true,
        consent.mode,
        count,
        if locale == "ko" {
            "지금까지의 명시 피드백과 반복 관찰을 바탕으로 버틀러가 조심스럽게 형성한 이해입니다. 단정이 아니라 현재까지의 작업 가설입니다."
        } else {
            "This is Butler's careful current understanding from explicit feedback and repeated observations. It is a working interpretation, not a fixed judgment."
        },
        bullets,
    ))
}

/// The order categories are summarized in.
const REFLECTIVE_ORDER: [&str; 11] = [
    "cares",
    "values",
    "epistemic_style",
    "communication",
    "aesthetics",
    "boundaries",
    "agency",
    "identity",
    "narrative",
    "affective_landscape",
    "relationships",
];

/// Up to eight bullets of stable entries, in category order, labeled in
/// the locale.
fn reflective_bullets(entries: &[StoredEntry], locale: &str) -> Vec<String> {
    let mut bullets = Vec::new();
    for category in REFLECTIVE_ORDER {
        for entry in entries.iter().filter(|entry| entry.category == category) {
            let facet = entry.understanding.facet_text();
            let label = if locale == "ko" {
                category_ko(category)
            } else {
                category
            };
            bullets.push(format!(
                "{}{suffix}: {}",
                label,
                entry.understanding.summary_text(),
                suffix = facet.map(|facet| format!("/{facet}")).unwrap_or_default()
            ));
            if bullets.len() == 8 {
                break;
            }
        }
        if bullets.len() == 8 {
            break;
        }
    }
    bullets
}

fn summary(
    enabled: bool,
    mode: ProfilingMode,
    count: usize,
    text: &str,
    bullets: Vec<String>,
) -> ReflectiveProfileSummary {
    ReflectiveProfileSummary {
        ok: true,
        profiling_enabled: enabled,
        mode,
        entry_count: count,
        summary: text.into(),
        bullets,
        raw_profile_included: false,
    }
}
fn unique(values: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    values
        .into_iter()
        .filter(|value| {
            let value = butler_core::public_text::trim_js_whitespace(value);
            !value.is_empty() && seen.insert(value.to_owned())
        })
        .collect()
}
fn hints(values: &[String]) -> Vec<String> {
    values
        .iter()
        .map(|value| super::naming::collapse_js_whitespace(value))
        .filter(|value| !value.is_empty())
        .map(|value| super::naming::bounded(&value, MAX_HINT_UNITS))
        .take(MAX_HINTS)
        .collect()
}
fn category_ko(value: &str) -> &str {
    match value {
        "identity" => "정체성",
        "cares" => "관심",
        "values" => "가치",
        "narrative" => "서사",
        "agency" => "목표",
        "epistemic_style" => "판단 방식",
        "communication" => "소통 방식",
        "affective_landscape" => "정서적 패턴",
        "relationships" => "관계",
        "aesthetics" => "취향",
        "boundaries" => "경계",
        _ => value,
    }
}
