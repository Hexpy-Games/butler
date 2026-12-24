//! Removal of the instructions that only ever applied to deleted chats. A rule
//! that also applied to all chats, a project or another chat is left as it is.
use super::*;
use inventory::{Entry, Inventory, read_json};
use journal::Captured;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};
use transaction::{Receipt, Request};

/// Everything stored under one rule handle.
#[derive(Default)]
struct Rule {
    record: Option<String>,
    current: Option<Entry>,
    /// The session scope of every remembered version.
    scopes: Vec<Option<String>>,
    remembered: BTreeSet<String>,
    captures: Vec<PathBuf>,
    operations: Vec<PathBuf>,
}

impl Rule {
    fn add_version(&mut self, request: &Request) {
        if let Request::Remember { input, .. } = request {
            self.scopes.push(input.scope_session_id.clone());
            self.remembered.extend(input.operation_id.clone());
        }
    }

    fn active(&self) -> Option<&Entry> {
        self.current
            .as_ref()
            .filter(|entry| entry.state == "active")
    }
}

impl RememberedRuleOwner {
    /// Deletes every instruction that only ever applied to these chats.
    pub async fn purge_sessions(
        &self,
        sessions: BTreeSet<String>,
        cancellation: CancellationToken,
    ) -> CognitionResult<()> {
        let owner = self.clone();
        let published = tokio::task::spawn_blocking(move || {
            active_memory_descriptor_exists(&owner.data_root, &owner.environment)
        })
        .await
        .map_err(failure_source)??;
        if !published {
            return Ok(());
        }
        let lock = self.environment.consolidation_lock(&self.data_root);
        let coordinator = self.coordinator.clone();
        let request = CognitionWriteAcquire {
            lock_path: lock.clone(),
            purpose: Some("remembered_rule".into()),
            deadline_at_epoch_ms: None,
            cancellation: Some(cancellation.clone()),
        };
        let executor = tokio::runtime::Handle::current();
        // The coordinator performs SQLite attempts synchronously.
        let lease = tokio::task::spawn_blocking(move || {
            executor.block_on(coordinator.acquire(request, CognitionWaitClass::Background))
        })
        .await
        .map_err(failure_source)?
        .map_err(CognitionError::from)?
        .ok_or_else(|| failure("rule_write_busy"))?;
        let owner = self.clone();
        tokio::task::spawn_blocking(move || {
            lease.assert_for_path(&lock).map_err(CognitionError::from)?;
            let result = owner.authority().and_then(|()| {
                if cancellation.is_cancelled() {
                    return Err(failure("rule_write_cancelled"));
                }
                purge_locked(&owner, &sessions)
            });
            let released = lease.release(result.is_ok()).map_err(CognitionError::from);
            result.and(released)
        })
        .await
        .map_err(failure_source)??;
        self.coordinator.invalidate_inventory();
        Ok(())
    }
}

fn purge_locked(owner: &RememberedRuleOwner, sessions: &BTreeSet<String>) -> CognitionResult<()> {
    // Nothing may still be pending while the versions are read.
    journal::drain_locked(owner)?;
    transaction::run(owner, None)?;
    for (handle, rule) in scan(owner)? {
        if let Some(entry) = rule.active()
            && chat_only(owner, &rule, sessions)?
        {
            forget(owner, handle, entry)?;
        }
    }
    let _serial = journal::SERIAL.lock();
    // Read again: forgetting added a receipt to remove.
    for (handle, rule) in scan(owner)? {
        if chat_only(owner, &rule, sessions)? {
            erase(owner, &handle, &rule)?;
        }
    }
    remove_endings(owner, sessions)
}

fn json_files(directory: &Path) -> CognitionResult<Vec<PathBuf>> {
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(failure_source(error)),
    };
    let mut files = Vec::new();
    for entry in entries {
        let path = entry.map_err(failure_source)?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            files.push(path);
        }
    }
    Ok(files)
}

/// Reads every receipt before anything is removed: one that cannot be read
/// fails the whole purge.
fn scan(owner: &RememberedRuleOwner) -> CognitionResult<BTreeMap<String, Rule>> {
    let root = owner.root();
    ensure_data_authority(
        &owner.data_root,
        &[&root.join("operations"), &root.join("capture-receipts")],
    )?;
    let mut rules = BTreeMap::<String, Rule>::new();
    for path in json_files(&root.join("operations"))? {
        let receipt: Receipt = read_json(&path)?.ok_or_else(|| failure("rule_receipt_missing"))?;
        let rule = rules.entry(receipt.result.rule).or_default();
        rule.add_version(&receipt.request);
        rule.operations.push(path);
    }
    for path in json_files(&root.join("capture-receipts"))? {
        let row: Captured = read_json(&path)?.ok_or_else(|| failure("rule_receipt_missing"))?;
        let rule = rules.entry(row.entry.handle).or_default();
        rule.add_version(&row.request);
        rule.record = Some(row.entry.record_id);
        rule.captures.push(path);
    }
    let inventory = Inventory::read(&root)?;
    for (handle, rule) in &mut rules {
        rule.current = match inventory.find(handle) {
            Some(entry) => Some(entry.clone()),
            None => read_json(&root.join("handles").join(format!("{handle}.json")))?,
        };
        if let Some(entry) = &rule.current {
            rule.record = Some(entry.record_id.clone());
        }
    }
    Ok(rules)
}

fn chat_only(
    owner: &RememberedRuleOwner,
    rule: &Rule,
    sessions: &BTreeSet<String>,
) -> CognitionResult<bool> {
    let within = |scope: Option<&str>| scope.is_some_and(|scope| sessions.contains(scope));
    let scoped = !rule.scopes.is_empty()
        && rule.scopes.iter().all(|scope| within(scope.as_deref()))
        && rule
            .active()
            .is_none_or(|entry| within(entry.scope_session_id.as_deref()));
    Ok(scoped && history_known(owner, rule)?)
}

/// Whether no version is older than the receipts: the scope of such a version
/// is unknown, so it may have applied elsewhere.
fn history_known(owner: &RememberedRuleOwner, rule: &Rule) -> CognitionResult<bool> {
    let Some(record) = &rule.record else {
        return Ok(true);
    };
    super::super::write::validate_record_id(record)?;
    let memory_root = owner.environment.memory_root(&owner.data_root);
    let unknown_write = read_binding(&memory_root, record)?.is_some_and(|binding| {
        binding.operations.iter().any(|operation| {
            operation.state == "written" && !rule.remembered.contains(&operation.operation_id)
        })
    });
    if unknown_write {
        return Ok(false);
    }
    for path in json_files(&owner.root().join("archive").join(record))? {
        let archived: Option<serde_json::Value> = read_json(&path)?;
        if archived.is_some_and(|archived| {
            archived
                .get("binding")
                .is_none_or(serde_json::Value::is_null)
        }) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn forget(owner: &RememberedRuleOwner, handle: String, entry: &Entry) -> CognitionResult<()> {
    let operation_id = format!("session_end:{handle}:{}", entry.revision);
    let target = RememberedRuleTarget {
        handle,
        expected_revision: entry.revision.clone(),
        project_id: entry.project_id.clone(),
    };
    transaction::run(
        owner,
        Some(Request::Forget {
            target,
            operation_id,
            conversation_session_id: None,
            conversation_message_id: None,
        }),
    )
    .map(drop)
}

fn remove_file(owner: &RememberedRuleOwner, path: &Path) -> CognitionResult<()> {
    ensure_data_authority(&owner.data_root, &[path])?;
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(failure_source(error)),
        _ => Ok(()),
    }
}

fn sync_directory(path: &Path) -> CognitionResult<()> {
    if path.try_exists().map_err(failure_source)? {
        butler_platform::secure_fs::sync_path(path).map_err(failure_source)?;
    }
    Ok(())
}

/// Operation receipts go last, so an interrupted run still finds the rule.
fn erase(owner: &RememberedRuleOwner, handle: &str, rule: &Rule) -> CognitionResult<()> {
    let root = owner.root();
    if let Some(record) = &rule.record {
        super::super::write::validate_record_id(record)?;
        remove_file(owner, &root.join(format!("{record}.md")))?;
        remove_file(owner, &root.join(format!("{record}.source.json")))?;
        let archive = root.join("archive").join(record);
        ensure_data_authority(&owner.data_root, &[&archive])?;
        butler_platform::secure_fs::remove_tree(&archive).map_err(failure_source)?;
        let current = format!("{}.json", sha256(record.as_bytes()));
        remove_file(owner, &root.join("capture-current").join(current))?;
    }
    remove_file(owner, &root.join("handles").join(format!("{handle}.json")))?;
    for path in rule.captures.iter().chain(&rule.operations) {
        remove_file(owner, path)?;
    }
    for directory in [
        "archive",
        "capture-current",
        "handles",
        "capture-receipts",
        "operations",
    ] {
        sync_directory(&root.join(directory))?;
    }
    sync_directory(&root)
}

/// A chat's end marker stays while a rule that is kept still depends on it.
fn remove_endings(owner: &RememberedRuleOwner, sessions: &BTreeSet<String>) -> CognitionResult<()> {
    let root = owner.root();
    let inventory = Inventory::read(&root)?;
    let used: BTreeSet<&str> = inventory
        .scopes
        .values()
        .flat_map(|rows| rows.values())
        .filter_map(|entry| entry.scope_session_id.as_deref())
        .collect();
    let directory = root.join("session-ends");
    for session in sessions {
        if !used.contains(session.as_str()) {
            remove_file(owner, &directory.join(sha256(session.as_bytes())))?;
        }
    }
    sync_directory(&directory)
}
