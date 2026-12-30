//! Ordinary Turn closeout from the durable journal's ordered result pages.

pub(super) mod artifacts;
mod changed;

use std::sync::Arc;

use butler_turn::btcc::{BtccError, JournalCloseout, ToolJournalRepository};
use pulldown_cmark::{Event, Parser, Tag};

pub(super) async fn collect(
    journal: &Arc<ToolJournalRepository>,
    turn_id: &str,
    workspace: &str,
) -> Result<JournalCloseout, BtccError> {
    let mut artifacts = artifacts::ArtifactCollector::default();
    let mut changed = changed::ChangedCollector::default();
    let mut answer_blocks = Vec::new();
    let mut proposal = None;
    let mut after = 0;
    loop {
        let page = journal
            .closeout_page(turn_id.to_owned(), after, 8)
            .await
            .map_err(BtccError::from)?;
        if page.is_empty() {
            break;
        }
        let count = page.len();
        for row in &page {
            if row.status == "completed" && !crate::host::GuidedTools::supports(&row.tool_name) {
                return Err(BtccError::relayed(
                    "guided_journal_closeout_unbound",
                    "A durable tool result requires its native closeout projection",
                ));
            }
            if row.status == "completed" {
                artifacts.add(row)?;
                changed.add(row)?;
                let accepted = row
                    .result
                    .as_ref()
                    .is_some_and(|r| r.field("ok").ok().flatten() == Some("true"));
                if row.tool_name == "propose_plan" && accepted {
                    let arguments: serde_json::Value = row.arguments.read().map_err(invalid)?;
                    proposal = arguments["title"].as_str().map(|title| {
                        butler_core::public_text::trim_js_whitespace(title).to_owned()
                    });
                }
                if row.tool_name == "answer_blocks" && accepted {
                    let mut spec: serde_json::Value = row.arguments.read().map_err(invalid)?;
                    butler_runtime::capabilities::answer_blocks::normalize(&mut spec);
                    butler_runtime::capabilities::answer_blocks::accept(
                        &mut answer_blocks,
                        &row.call_id,
                        spec,
                    );
                }
            }
            after = row.rowid;
        }
        // Drops every raw JSON body before the next SQLite actor operation.
        drop(page);
        if count < 8 {
            break;
        }
    }
    let changed_files = changed
        .finish()
        .into_iter()
        .map(|mut file| {
            if let Some(path) = artifacts::source_label(&file.path, workspace) {
                file.path = path;
            }
            file
        })
        .collect::<Vec<_>>();
    let outputs = std::mem::take(&mut artifacts.outputs);
    let documents = std::mem::take(&mut artifacts.documents);
    let artifacts = artifacts::with_changed_files(artifacts.finish(), &changed_files, workspace);
    Ok(JournalCloseout {
        outputs,
        documents,
        artifacts,
        changed_files,
        answer_blocks,
        proposal,
    })
}

/// A workspace file the reply shows as a Markdown image is declared by that
/// reply, as if it were passed to deliver_files. Failing targets and files
/// already attached as deliverables are skipped. A working entry for the same
/// file is replaced.
pub(super) async fn shown_files(
    mut closeout: JournalCloseout,
    content: &str,
    tools: &crate::host::GuidedTools,
) -> JournalCloseout {
    let targets: Vec<_> = Parser::new(content)
        .filter_map(|event| match event {
            Event::Start(Tag::Image { dest_url, .. }) => Some(dest_url.into_string()),
            _ => None,
        })
        .collect();
    if targets.is_empty() {
        return closeout;
    }
    for value in tools.shown_files(targets).await {
        let Some(artifact) = artifacts::final_artifact(&value) else {
            continue;
        };
        if let Some(index) = closeout.artifacts.iter().position(|existing| {
            existing.safe_path_label == artifact.safe_path_label
                || existing.source.as_deref() == Some(&artifact.safe_path_label)
        }) {
            if !closeout.artifacts[index].deliverable {
                closeout.artifacts[index] = artifact;
            }
        } else if closeout.artifacts.len() < 12 {
            closeout.artifacts.push(artifact);
        }
    }
    closeout.artifacts.sort_by_key(|a| !a.deliverable);
    closeout
}

pub(super) async fn handoff(
    mut closeout: JournalCloseout,
    turn: &str,
) -> Result<JournalCloseout, BtccError> {
    let turn = turn.to_owned();
    closeout.artifacts = tokio::task::spawn_blocking(move || {
        for artifact in &mut closeout.artifacts {
            if let Some(path) = &artifact.staged_path {
                let durable =
                    butler_platform::secure_fs::handoff_staged(std::path::Path::new(path), &turn)?;
                artifact.staged_path = Some(durable.to_string_lossy().into_owned());
            }
        }
        Ok::<_, std::io::Error>(closeout.artifacts)
    })
    .await
    .map_err(|error| BtccError::relayed("deliverable_handoff_failed", error.to_string()))?
    .map_err(|error| BtccError::relayed("deliverable_handoff_failed", error.to_string()))?;
    Ok(closeout)
}

fn invalid(error: butler_core::json::JsonError) -> BtccError {
    BtccError::relayed("guided_journal_result_invalid", error.to_string()).with_source(error)
}

fn trimmed(value: &str) -> &str {
    value.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
}

fn safe_path(value: &str, artifact: bool) -> Option<String> {
    let normalized = trimmed(value).replace('\\', "/");
    if !artifact && std::path::Path::new(&normalized).is_absolute() {
        return Some(normalized);
    }
    if normalized.is_empty()
        || normalized.starts_with('/')
        || normalized
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || (artifact && normalized.split('/').next() != Some("artifacts"))
    {
        return None;
    }
    Some(normalized)
}

/// An answer that pictures an item in its blocks shows that picture once: a
/// capture of the same item's page (its own or a delegated result's) is not
/// attached beside it. Captures of other pages and every other file stay.
pub(super) fn without_pictured(mut closeout: JournalCloseout) -> JournalCloseout {
    let pictured =
        butler_runtime::capabilities::answer_blocks::pictured_sources(&closeout.answer_blocks);
    if pictured.is_empty() {
        return closeout;
    }
    closeout.artifacts.retain(|artifact| {
        artifact.kind != butler_turn::btcc::ArtifactKind::Image
            || artifact
                .source_url
                .as_deref()
                .and_then(butler_runtime::capabilities::answer_blocks::page_identity)
                .is_none_or(|page| !pictured.contains(&page))
    });
    closeout
}

/// Child results precede local edits; the latest file record wins by path.
pub(super) fn merge_files(mut child: JournalCloseout, own: JournalCloseout) -> JournalCloseout {
    let mut merged = JournalCloseout {
        artifacts: Vec::new(),
        changed_files: Vec::new(),
        answer_blocks: own.answer_blocks,
        proposal: own.proposal,
        outputs: child.outputs,
        documents: child.documents,
    };
    for output in own.outputs {
        if !merged.outputs.contains(&output) {
            merged.outputs.push(output);
        }
    }
    for document in own.documents {
        if !merged.documents.contains(&document) {
            merged.documents.push(document);
        }
    }
    child.changed_files.extend(own.changed_files);
    child.artifacts.extend(own.artifacts);
    for file in child.changed_files {
        if let Some(previous) = merged
            .changed_files
            .iter_mut()
            .find(|item| item.path == file.path)
        {
            *previous = file;
        } else {
            merged.changed_files.push(file);
        }
    }
    for mut artifact in child.artifacts {
        if let Some(previous) = merged
            .artifacts
            .iter_mut()
            .find(|item| item.safe_path_label == artifact.safe_path_label)
        {
            artifact.deliverable |= previous.deliverable;
            artifact.source = artifact.source.or_else(|| previous.source.clone());
            *previous = artifact;
        } else {
            merged.artifacts.push(artifact);
        }
    }
    merged.artifacts.sort_by_key(|a| !a.deliverable);
    merged.artifacts.truncate(12);
    merged
}
