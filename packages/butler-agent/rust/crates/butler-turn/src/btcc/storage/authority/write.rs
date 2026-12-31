use rusqlite::{Connection, TransactionBehavior, params};

use crate::btcc::authority::contracts::{
    AuthorityError, AuthorityRecord, AuthorityResult, DecisionWrite, OutcomeWrite,
};

use super::query;

pub(super) fn revoke_permission(
    db: &Connection,
    owner: &str,
    grant_ref: &str,
    now: &str,
) -> AuthorityResult<()> {
    db.execute(
        "UPDATE btcc_conversation_permissions SET revoked_at=?1 \
        WHERE owner_session_id=?2 AND grant_ref=?3 AND revoked_at IS NULL",
        params![now, owner, grant_ref],
    )
    .map_err(query::sql)?;
    Ok(())
}
pub(super) fn insert(
    db: &mut Connection,
    record: &AuthorityRecord,
    mode: &crate::btcc::AccessMode,
    turn_grant_key: Option<&str>,
) -> AuthorityResult<()> {
    let folder_offer = offer_json(record)?;
    let transaction = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(query::sql)?;
    transaction
        .execute(
            "INSERT INTO btcc_authority_requests (
        request_id, request_ref, identity_sha256, owner_session_id,
        source_session_id, source_turn_id, source_work_id, workspace_path,
        plan_revision_id, action_key, authority_generation, capability,
        normalized_target, normalized_input_json, model_ref, reasoning_effort,
        category, reason, executable, command_count, decision,
        schedule_client_message_id, schedule_input_text, private_alternative_input, outcome,
        outcome_receipt_json, close_reason, close_scope, closed_at,
        created_at, updated_at, source_call_id, reusable, folder_offer_json, turn_grant_key
      ) VALUES (
        ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12,
        ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22,
        ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35
      ) ON CONFLICT DO NOTHING",
            params![
                record.request_id,
                record.request_ref,
                record.identity_sha256,
                record.owner_session_id,
                record.source_session_id,
                record.source_turn_id,
                record.source_work_id,
                record.workspace_path,
                record.plan_revision_id,
                record.action_key,
                record.authority_generation,
                record.capability,
                record.normalized_target,
                record.normalized_input_json,
                record.model_ref,
                record.reasoning_effort,
                record.category,
                record.reason,
                record.executable,
                record.command_count,
                record.decision.as_str(),
                record.schedule_client_message_id,
                record.schedule_input_text,
                record.private_alternative_input,
                record.outcome.as_str(),
                record.outcome_receipt_json,
                record.close_reason,
                record.close_scope,
                record.closed_at,
                record.created_at,
                record.updated_at,
                record.source_call_id,
                record.reusable,
                folder_offer,
                turn_grant_key,
            ],
        )
        .map_err(query::sql)?;
    await_source_call(&transaction, record)?;
    super::access_revision::remember_request(&transaction, &record.request_ref, mode)?;
    transaction.commit().map_err(query::sql)
}
/// Marks the tool call that raised the request as waiting for its answer.
fn await_source_call(
    transaction: &rusqlite::Transaction<'_>,
    record: &AuthorityRecord,
) -> AuthorityResult<()> {
    let Some(call) = record
        .source_call_id
        .as_deref()
        .filter(|value| !value.is_empty())
    else {
        return Ok(());
    };
    let changed = transaction
        .execute(
            "UPDATE btcc_guided_tool_calls SET status='awaiting_authority' \
            WHERE call_id=?1 AND turn_id=?2 AND status IN ('started','awaiting_authority')",
            params![call, record.source_turn_id],
        )
        .map_err(query::sql)?;
    if changed != 1 {
        return Err(AuthorityError::policy("authority_source_call_not_pending"));
    }
    Ok(())
}
fn offer_json(record: &AuthorityRecord) -> AuthorityResult<Option<String>> {
    record
        .folder_offer
        .as_ref()
        .map(serde_json::to_string)
        .transpose()
        .map_err(|error| AuthorityError::policy("authority_request_corrupt").with_source(error))
}
pub(super) fn decide(
    db: &mut Connection,
    write: DecisionWrite,
) -> AuthorityResult<Option<AuthorityRecord>> {
    let transaction = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(query::sql)?;
    let decision = write.action.decision().as_str();
    let schedule = write.action.schedule_text();
    let changed = transaction.execute("UPDATE btcc_authority_requests \
        SET decision=?1, schedule_input_text=?2, allow_scope=?3, \
        private_alternative_input=CASE WHEN ?4='modified' THEN ?5 ELSE private_alternative_input END, \
        updated_at=?6 WHERE request_ref=?7 AND owner_session_id=?8 AND source_session_id=?9 \
        AND decision='pending' AND close_reason IS NULL AND source_call_id IS NOT NULL \
        AND EXISTS (SELECT 1 FROM btcc_turns source \
        WHERE source.turn_id=btcc_authority_requests.source_turn_id AND source.semantic_state='admitted' \
        AND ((source.suspension_reason='authority_pending' \
        AND json_extract(source.authority_continuation_json,'$.requestRef')=request_ref) \
        OR EXISTS (SELECT 1 FROM json_each(source.authority_continuation_json, \
        '$.batch.concurrentCallIds') sibling WHERE sibling.value=source_call_id)))",
        params![decision,schedule,write.allow_scope,
            decision,write.alternative_input,write.now,write.request_ref,write.owner_session_id,
            write.source_session_id]).map_err(query::sql)?;
    if changed != 1 {
        transaction.commit().map_err(query::sql)?;
        return Ok(None);
    }
    super::access_revision::record(&transaction, &write)?;
    if let Some(grant) = write.permission {
        transaction.execute("INSERT INTO btcc_conversation_permissions \
            (grant_ref, owner_session_id, workspace_path, scope_key, title, description, created_at) \
            VALUES (?1,?2,?3,?4,?5,?6,?7) \
            ON CONFLICT(grant_ref) DO UPDATE SET revoked_at=NULL, created_at=excluded.created_at",
            params![grant.grant_ref,grant.owner_session_id,grant.workspace_path,grant.scope_key,
                grant.title,grant.description,grant.created_at]).map_err(query::sql)?;
    }
    for rule in &write.rules {
        if command_allow_blocked(&transaction, rule)? {
            continue;
        }
        supersede_folder_rules(&transaction, rule, &write.now)?;
        add_permission_rule(&transaction, rule)?;
    }
    let stored = query::find(&transaction, "request_ref", &write.request_ref)?;
    transaction.commit().map_err(query::sql)?;
    Ok(stored)
}
pub(super) fn claim_question_apply(db: &Connection, request_ref: &str) -> AuthorityResult<bool> {
    db.execute(
        "UPDATE btcc_authority_requests SET outcome='uncertain' WHERE request_ref=?1 \
         AND capability='ask_user' AND decision='modified' AND outcome='pending' \
         AND json_extract(private_alternative_input,'$.status')='answered'",
        [request_ref],
    )
    .map(|count| count != 0)
    .map_err(query::sql)
}

pub(super) fn finish_question_apply(db: &Connection, request_ref: &str) -> AuthorityResult<()> {
    db.execute(
        "UPDATE btcc_authority_requests SET outcome='applied' WHERE request_ref=?1 \
         AND capability='ask_user' AND decision='modified' AND outcome='uncertain' \
         AND json_extract(private_alternative_input,'$.status')='answered'",
        [request_ref],
    )
    .map(|_| ())
    .map_err(query::sql)
}

pub(super) fn record_outcome(db: &Connection, write: &OutcomeWrite) -> AuthorityResult<()> {
    db.execute(
        "UPDATE btcc_authority_requests \
        SET outcome=?1, outcome_receipt_json=COALESCE(?2,outcome_receipt_json), updated_at=?3 \
        WHERE request_ref=?4 AND source_work_id=?5 AND decision='allowed' \
        AND outcome IN ('pending','failed')",
        params![
            write.status,
            write.receipt_json,
            write.now,
            write.request_ref,
            write.source_work_id
        ],
    )
    .map_err(query::sql)?;
    Ok(())
}

pub(super) fn record_question_followup(
    db: &Connection,
    request_ref: &str,
    response: &str,
    now: &str,
) -> AuthorityResult<()> {
    db.execute("UPDATE btcc_authority_requests SET outcome_receipt_json=?1, updated_at=?2 WHERE request_ref=?3 AND capability='ask_user' AND decision='modified' AND outcome_receipt_json IS NULL", params![response, now, request_ref]).map_err(query::sql)?;
    Ok(())
}

pub(super) fn settle_question_followup(db: &Connection, request_ref: &str) -> AuthorityResult<()> {
    db.execute("UPDATE btcc_authority_requests SET outcome='applied' WHERE request_ref=?1 AND capability='ask_user' AND outcome_receipt_json IS NOT NULL AND outcome='pending'", [request_ref]).map_err(query::sql)?;
    Ok(())
}

/// Validate owners before changing anything; retries of a revoked grant succeed.
pub(super) fn revoke_permissions(
    db: &mut Connection,
    grants: &[(String, String)],
    now: &str,
) -> AuthorityResult<()> {
    let tx = db
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(query::sql)?;
    for (owner, reference) in grants {
        let sql = if reference.starts_with("rule-") {
            "SELECT EXISTS(SELECT 1 FROM btcc_permission_rules WHERE rule_id=?1 AND IFNULL(owner_session_id,'')=?2 AND kind IN ('command_prefix','read_folder','write_folder','command_folder','read_folder_ask','write_folder_ask','command_folder_ask'))"
        } else {
            "SELECT EXISTS(SELECT 1 FROM btcc_conversation_permissions WHERE grant_ref=?1 AND owner_session_id=?2)"
        };
        let exists: bool = tx
            .query_row(sql, params![reference, owner], |row| row.get(0))
            .map_err(query::sql)?;
        if !exists {
            return Err(AuthorityError::policy("authority_permission_not_found"));
        }
    }
    for (owner, reference) in grants {
        if reference.starts_with("rule-") {
            revoke_permission_rule(&tx, reference, now)?;
        } else {
            revoke_permission(&tx, owner, reference, now)?;
        }
    }
    tx.commit().map_err(query::sql)
}

pub(super) fn add_permission_rule(
    db: &Connection,
    rule: &crate::btcc::PermissionRuleRow,
) -> AuthorityResult<()> {
    db.execute(
        "INSERT OR IGNORE INTO btcc_permission_rules
         (rule_id, effect, kind, pattern, owner_session_id, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
        params![
            rule.rule_id,
            rule.effect,
            rule.kind,
            rule.pattern,
            rule.owner_session_id,
            rule.created_at
        ],
    )
    .map_err(query::sql)?;
    Ok(())
}

/// A new allow for every chat ends the ask of its kind at its folder. A new
/// ask ends every allow of its kind at or inside its folder, in every chat,
/// read now inside the decision transaction.
fn supersede_folder_rules(
    db: &Connection,
    rule: &crate::btcc::PermissionRuleRow,
    now: &str,
) -> AuthorityResult<()> {
    let Some(allow) = crate::btcc::allow_kind(rule.kind) else {
        return Ok(());
    };
    if rule.effect != "ask" {
        db.execute(
            "UPDATE btcc_permission_rules SET revoked_at=?1 WHERE revoked_at IS NULL \
             AND kind=?2 AND pattern=?3 AND owner_session_id IS ?4",
            params![
                now,
                format!("{allow}_ask"),
                rule.pattern,
                rule.owner_session_id
            ],
        )
        .map_err(query::sql)?;
        return Ok(());
    }
    let mut statement = db
        .prepare_cached(
            "SELECT rule_id, pattern FROM btcc_permission_rules \
             WHERE effect='allow' AND kind=?1 AND revoked_at IS NULL",
        )
        .map_err(query::sql)?;
    let rows = statement
        .query_map([allow], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(query::sql)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(query::sql)?;
    let folder = std::path::Path::new(&rule.pattern);
    for (id, pattern) in rows {
        if butler_platform::secure_fs::is_within(std::path::Path::new(&pattern), folder) {
            revoke_permission_rule(db, &id, now)?;
        }
    }
    Ok(())
}

/// A command allow is not saved where a read or write ask governs its folder,
/// read now inside the decision transaction: commands can change files there.
fn command_allow_blocked(
    db: &Connection,
    rule: &crate::btcc::PermissionRuleRow,
) -> AuthorityResult<bool> {
    if rule.kind != "command_folder" || rule.effect != "allow" {
        return Ok(false);
    }
    let mut statement = db
        .prepare_cached(
            "SELECT kind, pattern, effect FROM btcc_permission_rules WHERE revoked_at IS NULL \
             AND kind IN ('read_folder','write_folder','read_folder_ask','write_folder_ask') \
             AND (owner_session_id IS NULL OR owner_session_id IS ?1)",
        )
        .map_err(query::sql)?;
    let entries = statement
        .query_map([&rule.owner_session_id], |row| {
            let (kind, pattern, effect): (String, String, String) =
                (row.get(0)?, row.get(1)?, row.get(2)?);
            Ok(
                crate::btcc::allow_kind(&kind).map(|kind| crate::btcc::FolderEntry {
                    kind,
                    folder: pattern.into(),
                    ask: effect == "ask",
                }),
            )
        })
        .map_err(query::sql)?
        .filter_map(Result::transpose)
        .collect::<Result<Vec<_>, _>>()
        .map_err(query::sql)?;
    Ok(crate::btcc::file_ask_governs(
        &entries,
        std::path::Path::new(&rule.pattern),
    ))
}

pub(super) fn revoke_permission_rule(db: &Connection, id: &str, now: &str) -> AuthorityResult<()> {
    db.execute(
        "UPDATE btcc_permission_rules SET revoked_at=?1 WHERE rule_id=?2 AND revoked_at IS NULL",
        params![now, id],
    )
    .map_err(query::sql)?;
    Ok(())
}
