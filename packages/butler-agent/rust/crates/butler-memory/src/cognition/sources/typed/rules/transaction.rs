//! A single lease-serialized pending intent, with per-operation durable receipts.
use super::inventory::{Entry, read_json, write_json};
use super::pending::Pending;
use super::*;
use std::{fs, path::Path};
mod commit;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) enum Request {
    Remember {
        input: ExplicitMemoryUpdateInput,
        target: Option<RememberedRuleTarget>,
    },
    Forget {
        target: RememberedRuleTarget,
        operation_id: String,
        conversation_session_id: Option<String>,
        conversation_message_id: Option<String>,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub(super) struct Intent {
    request: Request,
    pub entry: Entry,
    pub(super) text: String,
    binding: ExplicitRuleBinding,
    previous: Option<ExplicitRuleBinding>,
    previous_text: Option<String>,
    inventory: Inventory,
}

#[derive(Deserialize, Serialize)]
pub(super) struct Receipt {
    pub(super) request: Request,
    pub(super) result: RememberedRuleReceipt,
}

#[derive(Deserialize, Serialize)]
struct Archive {
    binding: Option<ExplicitRuleBinding>,
    revision: String,
    text: String,
}

#[derive(Clone, Copy)]
enum Selection {
    NewestAccepted,
    Committed,
}

type Message = (String, String);

pub(super) fn run(
    owner: &RememberedRuleOwner,
    request: Option<Request>,
) -> CognitionResult<Option<RememberedRuleReceipt>> {
    let root = owner.root();
    match pending::read(&root)? {
        Pending::Absent => {}
        Pending::Change(intent) => {
            commit::complete(owner, &intent)?;
        }
        Pending::Damaged(bytes) => commit::recover_damaged(owner, &root, &bytes)?,
    }
    let Some(request) = request else {
        return Ok(None);
    };
    let operation = operation_id(&request);
    if operation.is_empty() {
        return Err(failure("rule_operation_required"));
    }
    let path = root
        .join("operations")
        .join(format!("{}.json", sha256(operation.as_bytes())));
    ensure_data_authority(&owner.data_root, &[&path])?;
    if let Some(receipt) = read_json::<Receipt>(&path)? {
        if serde_json::to_value(&receipt.request).map_err(failure_source)?
            != serde_json::to_value(&request).map_err(failure_source)?
        {
            return Err(failure("rule_operation_conflict"));
        }
        return Ok(Some(RememberedRuleReceipt {
            replayed: true,
            ..receipt.result
        }));
    }
    let inventory = Inventory::read(&root)?;
    let entry = select(owner, &inventory, &request, Selection::Committed)?;
    if let Some(result) = already_forgotten(entry.as_ref(), &request) {
        write_json(
            &path,
            &Receipt {
                request,
                result: result.clone(),
            },
        )?;
        return Ok(Some(result));
    }
    let intent = prepare(owner, request, inventory, entry, Selection::Committed)?;
    commit::persist(owner, &root, &intent).map(Some)
}

fn operation_id(request: &Request) -> &str {
    match request {
        Request::Remember { input, .. } => input.operation_id.as_deref().unwrap_or(""),
        Request::Forget { operation_id, .. } => operation_id,
    }
}

pub(super) fn prepare_capture(
    owner: &RememberedRuleOwner,
    request: Request,
) -> CognitionResult<Intent> {
    let inventory = Inventory::read(&owner.root())?;
    let entry = select(owner, &inventory, &request, Selection::NewestAccepted)?;
    prepare(owner, request, inventory, entry, Selection::NewestAccepted)
}

fn prepare(
    owner: &RememberedRuleOwner,
    request: Request,
    mut inventory: Inventory,
    entry: Option<Entry>,
    selection: Selection,
) -> CognitionResult<Intent> {
    let root = owner.root();
    let id = entry
        .as_ref()
        .map(|r| r.record_id.clone())
        .unwrap_or_else(|| sha256(format!("explicit-rule:{}", operation_id(&request)).as_bytes()));
    let (previous, previous_text) =
        previous_state(owner, &root, &request, &id, entry.as_ref(), selection)?;
    let binding = binding(
        owner,
        &request,
        &id,
        previous.as_ref(),
        previous_text.as_deref(),
    )?;
    let text = match &request {
        Request::Remember { input, .. } => input.text.clone(),
        Request::Forget { .. } => previous_text
            .clone()
            .ok_or_else(|| failure("rule_text_missing"))?,
    };
    let entry = Entry {
        handle: entry
            .map(|r| r.handle)
            .unwrap_or(inventory.allocate(&root, &id)?),
        record_id: id,
        revision: binding.revision.clone(),
        content_hash: binding.content_hash.clone(),
        project_id: binding.project_id.clone(),
        state: binding.state.clone(),
        duration: match &request {
            Request::Remember { input, .. } => input.duration.clone(),
            Request::Forget { .. } => None,
        },
        expires_at: match &request {
            Request::Remember { input, .. } => input.expires_at.clone(),
            Request::Forget { .. } => None,
        },
        scope_session_id: match &request {
            Request::Remember { input, .. } => input.scope_session_id.clone(),
            Request::Forget { .. } => None,
        },
    };
    inventory.put(entry.clone());
    Ok(Intent {
        request,
        entry,
        text,
        binding,
        previous,
        previous_text,
        inventory,
    })
}

fn previous_state(
    owner: &RememberedRuleOwner,
    root: &Path,
    request: &Request,
    id: &str,
    entry: Option<&Entry>,
    selection: Selection,
) -> CognitionResult<(Option<ExplicitRuleBinding>, Option<String>)> {
    let previous = read_binding(&owner.environment.memory_root(&owner.data_root), id)?;
    if entry.is_none() {
        return Ok((
            previous.filter(|binding| binding.operation_id != operation_id(request)),
            None,
        ));
    }
    let revision = match previous.as_ref() {
        Some(binding) if binding.operation_id == operation_id(request) => binding
            .operations
            .iter()
            .rev()
            .nth(1)
            .map(|prior| prior.revision.as_str())
            .or_else(|| expected_revision(request)),
        Some(binding) => Some(binding.revision.as_str()),
        None => expected_revision(request),
    };
    // The archive precedes changes to the rule's text and binding.
    if let Some(revision) = revision
        && let Some(archive) = read_json::<Archive>(
            &root
                .join("archive")
                .join(id)
                .join(format!("{revision}.json")),
        )?
    {
        return Ok((archive.binding, Some(archive.text)));
    }
    let text = match fs::read_to_string(root.join(format!("{id}.md"))) {
        Ok(text) => text,
        Err(error)
            if matches!(selection, Selection::NewestAccepted)
                && error.kind() == std::io::ErrorKind::NotFound =>
        {
            super::journal::pending_text(root, id)
                .map_err(std::io::Error::other)
                .and_then(|text| text.ok_or(error))
                .map_err(failure_source)?
        }
        Err(error) => return Err(failure_source(error)),
    };
    Ok((previous, Some(text)))
}

fn expected_revision(request: &Request) -> Option<&str> {
    match request {
        Request::Remember { target, .. } => target.as_ref(),
        Request::Forget { target, .. } => Some(target),
    }
    .map(|target| target.expected_revision.as_str())
}

fn binding(
    owner: &RememberedRuleOwner,
    request: &Request,
    id: &str,
    previous: Option<&ExplicitRuleBinding>,
    previous_text: Option<&str>,
) -> CognitionResult<ExplicitRuleBinding> {
    let (text, project, session, message, state) = match request {
        Request::Remember { input, .. } => {
            if butler_core::public_text::trim_js_whitespace(&input.text).is_empty() {
                return Err(failure("rule_text_required"));
            }
            (
                &*input.text,
                input.project_id.clone(),
                input.conversation_session_id.clone(),
                input.conversation_message_id.clone(),
                "active",
            )
        }
        Request::Forget {
            target,
            conversation_session_id,
            conversation_message_id,
            ..
        } => (
            previous_text.unwrap_or(""),
            target.project_id.clone(),
            conversation_session_id.clone(),
            conversation_message_id.clone(),
            "forgotten",
        ),
    };
    if previous.is_some_and(|b| b.project_id != project) {
        return Err(failure("rule_binding_mismatch"));
    }
    let hash = sha256(text.as_bytes());
    let revision = revision(
        id,
        &hash,
        project.as_deref(),
        session.as_deref(),
        message.as_deref(),
        operation_id(request),
        state,
    )?;
    let mut operations = previous.map(|b| b.operations.clone()).unwrap_or_default();
    operations.push(RuleOperation {
        operation_id: operation_id(request).into(),
        revision: revision.clone(),
        state: if state == "active" {
            "written"
        } else if operation_id(request).starts_with("expired:") {
            "expired"
        } else if operation_id(request).starts_with("session_end:") {
            "session_end"
        } else {
            "forgotten"
        }
        .into(),
    });
    Ok(ExplicitRuleBinding {
        schema: "butler.explicit-rule-binding.v1".into(),
        state: state.into(),
        record_id: id.into(),
        revision,
        operation_id: operation_id(request).into(),
        content_hash: hash,
        project_id: project,
        conversation_session_id: session,
        conversation_message_id: message,
        observed_at: owner.publisher.now_iso(),
        operations,
    })
}

fn revision(
    id: &str,
    hash: &str,
    project: Option<&str>,
    session: Option<&str>,
    message: Option<&str>,
    operation: &str,
    state: &str,
) -> CognitionResult<String> {
    Ok(sha256(
        format!(
            "{}:{operation}:{state}",
            explicit_rule_revision(id, hash, project, session, message)?
        )
        .as_bytes(),
    ))
}

fn select(
    owner: &RememberedRuleOwner,
    inventory: &Inventory,
    request: &Request,
    selection: Selection,
) -> CognitionResult<Option<Entry>> {
    let (target, session, message) = match request {
        Request::Remember { input, target } => (
            target.as_ref(),
            input.conversation_session_id.as_ref(),
            input.conversation_message_id.as_ref(),
        ),
        Request::Forget {
            target,
            conversation_session_id,
            conversation_message_id,
            ..
        } => (
            Some(target),
            conversation_session_id.as_ref(),
            conversation_message_id.as_ref(),
        ),
    };
    let Some(target) = target else {
        return Ok(None);
    };
    let root = owner.root();
    let accepted = match selection {
        Selection::NewestAccepted => accepted_entry(&root, &target.handle)?,
        Selection::Committed => None,
    };
    let (entry, accepted_author) = match accepted {
        Some((entry, author)) => (entry, Some(author)),
        None => (
            selected_entry(&root, inventory, &target.handle)?
                .ok_or_else(|| failure("rule_handle_unknown"))?,
            None,
        ),
    };
    if entry.project_id != target.project_id {
        return Err(failure("rule_binding_mismatch"));
    }
    if entry.state != "active" && matches!(request, Request::Forget { .. }) {
        return Ok(Some(entry));
    }
    if entry.revision != target.expected_revision
        && (matches!(selection, Selection::NewestAccepted)
            || matches!(request, Request::Forget { .. }))
    {
        let author = match accepted_author {
            Some(author) => author,
            None => read_binding(
                &owner.environment.memory_root(&owner.data_root),
                &entry.record_id,
            )?
            .filter(|binding| binding.revision == entry.revision)
            .and_then(|binding| {
                binding
                    .conversation_session_id
                    .zip(binding.conversation_message_id)
            }),
        };
        if author
            .as_ref()
            .is_none_or(|(s, m)| session.zip(message) != Some((s, m)))
        {
            return Err(failure("rule_revision_stale"));
        }
    }
    if entry.state != "active" && matches!(request, Request::Remember { .. }) {
        return Err(failure("rule_forgotten"));
    }
    Ok(Some(entry))
}

fn accepted_entry(root: &Path, handle: &str) -> CognitionResult<Option<(Entry, Option<Message>)>> {
    let pending = match pending::read(root) {
        Ok(Pending::Change(intent)) if intent.entry.handle == handle => {
            if intent.entry.state != "active" {
                return Err(failure("rule_forgotten"));
            }
            Some(*intent)
        }
        Ok(Pending::Damaged(_)) | Err(_) if super::inventory::deletion_started(root, handle)? => {
            return Err(failure("rule_forgotten"));
        }
        _ => None,
    };
    if let Some(row) = super::journal::latest_capture(root, handle)? {
        let author = row
            .submitted
            .conversation_session_id
            .zip(row.submitted.conversation_message_id);
        return Ok(Some((row.entry, author)));
    }
    Ok(pending.map(|pending| {
        let author = pending
            .binding
            .conversation_session_id
            .zip(pending.binding.conversation_message_id);
        (pending.entry, author)
    }))
}

fn already_forgotten(entry: Option<&Entry>, request: &Request) -> Option<RememberedRuleReceipt> {
    let Request::Forget {
        target,
        operation_id,
        ..
    } = request
    else {
        return None;
    };
    entry.filter(|entry| entry.state == "forgotten")?;
    Some(RememberedRuleReceipt {
        rule: target.handle.clone(),
        operation_id: operation_id.clone(),
        state: "forgotten".into(),
        replayed: true,
        recall_state: None,
    })
}

fn selected_entry(
    root: &Path,
    inventory: &Inventory,
    handle: &str,
) -> CognitionResult<Option<Entry>> {
    if !(11..=65).contains(&handle.len())
        || !handle.starts_with('R')
        || !handle[1..].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(failure("rule_handle_invalid"));
    }
    if let Some(entry) = inventory.find(handle) {
        return Ok(Some(entry.clone()));
    }
    read_json(&root.join("handles").join(format!("{handle}.json")))
}
