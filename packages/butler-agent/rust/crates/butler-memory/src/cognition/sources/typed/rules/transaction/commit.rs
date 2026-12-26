//! Recoverable rule commit, archive and typed source exclusion.
use super::*;

pub(super) fn persist(
    owner: &RememberedRuleOwner,
    root: &Path,
    intent: &Intent,
) -> CognitionResult<RememberedRuleReceipt> {
    ensure_data_authority(
        &owner.data_root,
        &[&root.join("operations"), &root.join("pending.json")],
    )?;
    butler_platform::secure_fs::create_private_dir_all(&root.join("operations"))
        .map_err(failure_source)?;
    butler_platform::secure_fs::sync_path(root).map_err(failure_source)?;
    write_json(&root.join("pending.json"), intent)?;
    owner.checkpoint("intent", operation_id(&intent.request))?;
    complete(owner, intent)
}

pub(super) fn recover_damaged(
    owner: &RememberedRuleOwner,
    root: &Path,
    bytes: &[u8],
) -> CognitionResult<()> {
    let directory = root.join("damaged");
    let path = directory.join(format!("pending-{}.json", sha256(bytes)));
    ensure_data_authority(&owner.data_root, &[&path, &root.join("pending.json")])?;
    butler_platform::secure_fs::create_private_dir_all(&directory).map_err(failure_source)?;
    // Keep a durable copy before replacing or removing pending.json.
    super::super::super::write::write_atomic(&path, bytes)?;
    butler_platform::secure_fs::sync_path(root).map_err(failure_source)?;
    butler_core::diagnostic!("[memory] damaged rule intent copied to {}", path.display());

    let mut inventory = Inventory::read(root)?;
    let mut deletions = Vec::new();
    for row in inventory.scopes.values().flat_map(|rows| rows.values()) {
        if super::super::inventory::deletion_started(root, &row.handle)? {
            deletions.push(row.clone());
        }
    }
    if deletions.is_empty() {
        fs::remove_file(root.join("pending.json")).map_err(failure_source)?;
        return butler_platform::secure_fs::sync_path(root).map_err(failure_source);
    }
    for row in deletions {
        let request = recovered_forget(owner, &row)?;
        let intent = prepare(owner, request, inventory, Some(row), Selection::Committed)?;
        persist(owner, root, &intent)?;
        inventory = intent.inventory;
    }
    Ok(())
}

fn recovered_forget(owner: &RememberedRuleOwner, row: &Entry) -> CognitionResult<Request> {
    let binding = read_binding(
        &owner.environment.memory_root(&owner.data_root),
        &row.record_id,
    )?;
    let (operation_id, conversation_session_id, conversation_message_id) = binding
        .filter(|binding| binding.state == "forgotten")
        .map_or_else(
            || (format!("recovered:{}", row.revision), None, None),
            |binding| {
                (
                    binding.operation_id,
                    binding.conversation_session_id,
                    binding.conversation_message_id,
                )
            },
        );
    Ok(Request::Forget {
        target: RememberedRuleTarget {
            handle: row.handle.clone(),
            expected_revision: row.revision.clone(),
            project_id: row.project_id.clone(),
        },
        operation_id,
        conversation_session_id,
        conversation_message_id,
    })
}

pub(super) fn complete(
    owner: &RememberedRuleOwner,
    intent: &Intent,
) -> CognitionResult<RememberedRuleReceipt> {
    let root = owner.root();
    authorize(owner, intent, &root)?;
    butler_platform::secure_fs::create_private_dir_all(&root.join("handles"))
        .map_err(failure_source)?;
    write_json(
        &root
            .join("handles")
            .join(format!("{}.json", intent.entry.handle)),
        &intent.entry,
    )?;
    archive(&root, intent)?;
    owner.checkpoint("archive", operation_id(&intent.request))?;
    super::super::super::write::write_atomic(
        &root.join(format!("{}.md", intent.entry.record_id)),
        intent.text.as_bytes(),
    )?;
    write_json(
        &root.join(format!("{}.source.json", intent.entry.record_id)),
        &intent.binding,
    )?;
    owner.checkpoint("source", operation_id(&intent.request))?;
    exclude(owner, intent)?;
    owner.checkpoint("graph", operation_id(&intent.request))?;
    write_index(&root, intent)?;
    write_json(&root.join("manifest.json"), &intent.inventory)?;
    owner.checkpoint("index", operation_id(&intent.request))?;
    let notice = crate::cognition::TypedMemorySourceNotice::ExplicitRule {
        record_id: intent.entry.record_id.clone(),
        revision: intent.binding.revision.clone(),
        operation_id: intent.binding.operation_id.clone(),
    };
    // Temporary and session instructions apply only through Active Rules.
    // They never enter semantic recall, where an expired mandate could linger.
    if intent.entry.expires_at.is_none() && intent.entry.scope_session_id.is_none() {
        owner.publisher.publish_typed_source(&notice)?;
    }
    owner.checkpoint("notice", operation_id(&intent.request))?;
    receipt(owner, intent, &root)
}

fn receipt(
    owner: &RememberedRuleOwner,
    intent: &Intent,
    root: &std::path::Path,
) -> CognitionResult<RememberedRuleReceipt> {
    let result = RememberedRuleReceipt {
        rule: intent.entry.handle.clone(),
        operation_id: intent.binding.operation_id.clone(),
        state: intent.binding.state.clone(),
        replayed: false,
        recall_state: (intent.entry.state == "active").then(|| "pending".into()),
    };
    write_json(
        &root
            .join("operations")
            .join(format!("{}.json", sha256(result.operation_id.as_bytes()))),
        &Receipt {
            request: intent.request.clone(),
            result: result.clone(),
        },
    )?;
    owner.checkpoint("receipt", operation_id(&intent.request))?;
    fs::remove_file(root.join("pending.json")).map_err(failure_source)?;
    butler_platform::secure_fs::sync_path(root).map_err(failure_source)?;
    Ok(result)
}

fn archive(root: &std::path::Path, intent: &Intent) -> CognitionResult<()> {
    let Some(text) = &intent.previous_text else {
        return Ok(());
    };
    let path = root.join("archive").join(&intent.entry.record_id);
    butler_platform::secure_fs::create_private_dir_all(&path).map_err(failure_source)?;
    let revision = prior_revision(intent)
        .map(str::to_owned)
        .unwrap_or_else(|| sha256(text.as_bytes()));
    write_json(
        &path.join(format!("{revision}.json")),
        &Archive {
            binding: intent.previous.clone(),
            revision,
            text: text.clone(),
        },
    )
}

fn write_index(root: &std::path::Path, intent: &Intent) -> CognitionResult<()> {
    let filename = format!("{}.md", intent.entry.record_id);
    let prior = match fs::read_to_string(root.join("INDEX.md")) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(failure_source(error)),
    };
    let replacement = format!(
        "- [{}]({filename})",
        super::super::super::write::compact(&intent.text, 80)
    );
    let mut found = false;
    let mut lines = Vec::new();
    for line in prior.lines() {
        if line.contains(&format!("]({filename})")) {
            if !found && intent.entry.state == "active" {
                lines.push(replacement.clone());
            }
            found = true;
        } else {
            lines.push(line.to_owned());
        }
    }
    if !found && intent.entry.state == "active" {
        lines.push(replacement);
    }
    super::super::super::write::write_atomic(
        &root.join("INDEX.md"),
        format!("{}\n", lines.join("\n")).as_bytes(),
    )
}

/// Apply source lifecycle before acknowledging the saved operation.
fn exclude(owner: &RememberedRuleOwner, intent: &Intent) -> CognitionResult<()> {
    use crate::cognition::graph::{GraphRepository, TypedLifecycleInput};
    use crate::cognition::sources::TypedMemoryLifecycle;
    let forgotten = intent.binding.state == "forgotten";
    let revision = if forgotten {
        intent.binding.revision.as_str()
    } else if let Some(revision) = prior_revision(intent) {
        revision
    } else {
        return Ok(());
    };
    let legacy_operation = format!("legacy-rule:{}:{revision}", intent.entry.record_id);
    let operation = if forgotten {
        intent.binding.operation_id.as_str()
    } else {
        intent
            .previous
            .as_ref()
            .map(|binding| binding.operation_id.as_str())
            .unwrap_or(&legacy_operation)
    };
    let generation = resolve_active_generation(&owner.data_root, &owner.environment)?;
    ensure_data_authority(&owner.data_root, &[&generation.graph_path])?;
    let mut graph = GraphRepository::open(&generation.graph_path)?;
    let consumed = graph.consume_typed_lifecycle(TypedLifecycleInput {
        source_kind: "explicit_record",
        record_id: &intent.entry.record_id,
        revision,
        operation_id: operation,
        disposition: if forgotten {
            TypedMemoryLifecycle::Forgotten
        } else {
            TypedMemoryLifecycle::Superseded
        },
        now: &owner.publisher.now_iso(),
    });
    let closed = graph.close();
    consumed.and(closed)?;
    // An already acknowledged old observation must be explicitly republished.
    // A chat's own instruction was never published, so a forgotten one is not.
    if let Some(prior) = &intent.previous
        && !(forgotten && intent.entry.scope_session_id.is_some())
    {
        owner.publisher.publish_typed_source(
            &crate::cognition::TypedMemorySourceNotice::ExplicitRule {
                record_id: prior.record_id.clone(),
                revision: prior.revision.clone(),
                operation_id: prior.operation_id.clone(),
            },
        )?;
    }
    Ok(())
}
fn authorize(
    owner: &RememberedRuleOwner,
    intent: &Intent,
    root: &std::path::Path,
) -> CognitionResult<()> {
    ensure_data_authority(
        &owner.data_root,
        &[
            &root.join("archive").join(&intent.entry.record_id),
            &root
                .join("handles")
                .join(format!("{}.json", intent.entry.handle)),
            &root.join("operations"),
            &root.join("pending.json"),
            &root.join("manifest.json"),
            &root.join("INDEX.md"),
            &root.join(format!("{}.md", intent.entry.record_id)),
            &root.join(format!("{}.source.json", intent.entry.record_id)),
        ],
    )
}

/// Older global rules have no binding file; their authorised snapshot carries
/// the exact revision that must be archived and retired.
fn prior_revision(intent: &Intent) -> Option<&str> {
    intent
        .previous
        .as_ref()
        .map(|binding| binding.revision.as_str())
        .or_else(|| expected_revision(&intent.request))
}
