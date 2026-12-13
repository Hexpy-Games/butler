use super::contracts::{
    AuthorityAction, AuthorityDecisionInput, AuthorityDecisionResult, AuthorityError,
    AuthorityRecord, AuthorityRepository, AuthorityResult, DecisionWrite, RequestDecision,
};
use super::{permission, projection};

pub(super) fn decide(
    repository: &mut dyn AuthorityRepository,
    input: &AuthorityDecisionInput,
    collation: &butler_core::locale::LocaleCollation,
    clock: &dyn Fn() -> String,
    composer_mode: Option<crate::btcc::AccessMode>,
) -> AuthorityResult<AuthorityDecisionResult> {
    let action = if input.action == "answer" {
        AuthorityAction::Modify
    } else {
        AuthorityAction::parse(&input.action)
    };
    let alternative = alternative_input(input, action)?;
    let current = repository
        .find_ref(&input.request_ref)?
        .filter(|record| record.owner_session_id == input.owner_session_id)
        .filter(|record| {
            input
                .source_session_id
                .as_ref()
                .is_none_or(|session| &record.source_session_id == session)
        })
        .ok_or_else(|| AuthorityError::policy("authority_request_not_found"))?;
    if let Some(decision) = question_decision(
        repository,
        &current,
        input,
        alternative.as_deref(),
        collation,
        clock,
    )? {
        return Ok(decision);
    }
    if current.decision != RequestDecision::Pending {
        if same(&current, input, alternative.as_deref()) {
            return projection::decision(&current);
        }
        return Err(AuthorityError::policy(
            if action == AuthorityAction::Modify && current.decision == RequestDecision::Modified {
                "authority_modify_identity_mismatch"
            } else {
                "authority_decision_conflict"
            },
        ));
    }
    commit_decision(
        repository,
        input,
        current,
        alternative.as_deref(),
        action,
        collation,
        clock,
        composer_mode,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "the validated decision and its original identity commit together"
)]
fn commit_decision(
    repository: &mut dyn AuthorityRepository,
    input: &AuthorityDecisionInput,
    current: AuthorityRecord,
    alternative: Option<&str>,
    action: AuthorityAction,
    collation: &butler_core::locale::LocaleCollation,
    clock: &dyn Fn() -> String,
    composer_mode: Option<crate::btcc::AccessMode>,
) -> AuthorityResult<AuthorityDecisionResult> {
    let normalized: serde_json::Value = serde_json::from_str(&current.normalized_input_json)
        .map_err(|_| AuthorityError::policy("authority_request_corrupt"))?;
    let scopes = check_allow_scope(&current, input, &normalized)?;
    let now = clock();
    let rules = decision_rules(&current, input, action, scopes, &normalized, &now)?;
    let permission = if rules.is_empty()
        && action == AuthorityAction::Allow
        && input.allow_scope.as_deref() == Some("conversation")
    {
        let mut grant = permission::for_record(&current, collation)?;
        grant.created_at = clock();
        Some(grant)
    } else {
        None
    };
    let allow_scope = if action == AuthorityAction::Allow {
        execution_allow_scope(input)
    } else {
        "once"
    };
    let write = DecisionWrite {
        composer_mode: if matches!(action, AuthorityAction::Allow | AuthorityAction::Deny) {
            composer_mode
        } else {
            None
        },
        request_ref: input.request_ref.clone(),
        owner_session_id: input.owner_session_id.clone(),
        source_session_id: current.source_session_id,
        action,
        allow_scope: allow_scope.into(),
        permission,
        rules,
        alternative_input: alternative.map(str::to_owned),
        now,
    };
    let decided = repository.decide(write)?;
    if let Some(record) = decided {
        return projection::decision(&record);
    }
    if let Some(raced) = repository.find_ref(&input.request_ref)?
        && same(&raced, input, alternative)
    {
        return projection::decision(&raced);
    }
    Err(AuthorityError::policy("authority_decision_conflict"))
}
fn same(
    record: &AuthorityRecord,
    input: &AuthorityDecisionInput,
    alternative: Option<&str>,
) -> bool {
    let action = if input.action == "answer" {
        AuthorityAction::Modify
    } else {
        AuthorityAction::parse(&input.action)
    };
    record.decision == action.decision()
        && (action != AuthorityAction::Allow || record.allow_scope == execution_allow_scope(input))
        && (action != AuthorityAction::Modify
            || record.private_alternative_input.as_deref() == alternative)
}

fn execution_allow_scope(input: &AuthorityDecisionInput) -> &str {
    // The global scope belongs to the rule. The approved operation runs once.
    match input.allow_scope.as_deref() {
        None | Some("always") => "once",
        Some(scope) => scope,
    }
}

fn question_decision(
    repository: &mut dyn AuthorityRepository,
    current: &AuthorityRecord,
    input: &AuthorityDecisionInput,
    alternative: Option<&str>,
    collation: &butler_core::locale::LocaleCollation,
    clock: &dyn Fn() -> String,
) -> AuthorityResult<Option<AuthorityDecisionResult>> {
    if current.capability == "ask_user" {
        if input.action != "answer" {
            return Err(AuthorityError::policy("question_answer_invalid"));
        }
        let questions: super::questions::UserQuestions =
            serde_json::from_str(&current.normalized_input_json)
                .map_err(|_| AuthorityError::policy("authority_request_corrupt"))?;
        let response: super::questions::UserQuestionResponse =
            serde_json::from_str(alternative.unwrap_or(""))
                .map_err(|_| AuthorityError::policy("question_answer_invalid"))?;
        questions.validate_answer(&response)?;
        if current.decision == RequestDecision::Modified
            && current
                .private_alternative_input
                .as_deref()
                .is_some_and(|s| {
                    serde_json::from_str::<super::questions::UserQuestionResponse>(s).ok()
                        == Some(super::questions::UserQuestionResponse::Deferred)
                })
        {
            return super::questions::answer_deferred(
                repository, current, &response, collation, clock,
            )
            .map(Some);
        }
    } else if input.action == "answer" {
        return Err(AuthorityError::policy("question_answer_invalid"));
    }
    Ok(None)
}

fn alternative_input(
    input: &AuthorityDecisionInput,
    action: AuthorityAction,
) -> AuthorityResult<Option<String>> {
    if action == AuthorityAction::Modify {
        let value = input.alternative_input.as_deref().unwrap_or("");
        if butler_core::public_text::trim_js_whitespace(value).is_empty() {
            return Err(AuthorityError::policy("authority_modify_input_missing"));
        }
        if input.action != "answer" && value.len() > 16 * 1024 {
            return Err(AuthorityError::policy("authority_modify_input_too_large"));
        }
        Ok(Some(value.to_owned()))
    } else {
        Ok(None)
    }
}

type RuleScopes = (Option<Vec<String>>, Vec<(&'static str, Vec<String>)>);

/// The folder grants a card offers: each rule kind with its folders.
fn folder_grant(op: super::approval::ApprovalOperation) -> Vec<(&'static str, Vec<String>)> {
    [
        ("read_folder", op.read_folders),
        ("write_folder", op.write_folders),
        ("command_folder", op.command_folders),
    ]
    .into_iter()
    .filter_map(|(kind, folders)| folders.map(|folders| (kind, folders)))
    .collect()
}

fn decision_rules(
    current: &AuthorityRecord,
    input: &AuthorityDecisionInput,
    action: AuthorityAction,
    (prefixes, folders): RuleScopes,
    normalized: &serde_json::Value,
    now: &str,
) -> AuthorityResult<Vec<crate::btcc::PermissionRuleRow>> {
    use crate::btcc::PermissionRuleRow;
    let row = |effect, kind, pattern, scope| {
        PermissionRuleRow::new(
            effect,
            kind,
            pattern,
            (scope == "conversation").then(|| current.owner_session_id.clone()),
            now.to_owned(),
        )
    };
    if action == AuthorityAction::Allow && current.capability == "propose_permission_rule" {
        if normalized["kind"] == "folder_access" {
            return folder_access_rules(normalized, &current.owner_session_id, now);
        }
        let effect = match normalized["effect"].as_str() {
            Some("allow") => "allow",
            Some("deny") => "deny",
            _ => return Err(AuthorityError::policy("authority_request_corrupt")),
        };
        let kind = match normalized["kind"].as_str() {
            Some("folder") => "folder",
            Some("command_prefix") => "command_prefix",
            _ => return Err(AuthorityError::policy("authority_request_corrupt")),
        };
        let pattern = normalized["pattern"]
            .as_str()
            .ok_or_else(|| AuthorityError::policy("authority_request_corrupt"))?;
        let scope = normalized["scope"]
            .as_str()
            .filter(|value| matches!(*value, "always" | "conversation"))
            .ok_or_else(|| AuthorityError::policy("authority_request_corrupt"))?;
        return Ok(vec![row(effect, kind, pattern.to_owned(), scope)]);
    }
    let (effect, scope) = match (action, input.allow_scope.as_deref()) {
        (AuthorityAction::Allow, Some(scope @ ("always" | "conversation"))) => ("allow", scope),
        (AuthorityAction::Deny, Some("always")) => ("deny", "always"),
        _ => return Ok(Vec::new()),
    };
    let mut rules: Vec<_> = prefixes
        .into_iter()
        .flatten()
        .map(|pattern| row(effect, "command_prefix", pattern, scope))
        .collect();
    if action == AuthorityAction::Allow {
        for (kind, folders) in folders {
            rules.extend(
                folders
                    .into_iter()
                    .map(|folder| row("allow", kind, folder, scope)),
            );
        }
    }
    Ok(rules)
}

/// Rows of an approved folder_access proposal: an allow keeps the proposal's
/// scope; an ask is saved for every chat.
fn folder_access_rules(
    normalized: &serde_json::Value,
    owner: &str,
    now: &str,
) -> AuthorityResult<Vec<crate::btcc::PermissionRuleRow>> {
    let corrupt = || AuthorityError::policy("authority_request_corrupt");
    let pattern = normalized["pattern"].as_str().ok_or_else(corrupt)?;
    let scope = normalized["scope"]
        .as_str()
        .filter(|value| matches!(*value, "always" | "conversation"))
        .ok_or_else(corrupt)?;
    let access = normalized["access"]
        .as_object()
        .filter(|access| !access.is_empty())
        .ok_or_else(corrupt)?;
    access
        .iter()
        .map(|(key, value)| {
            let ask = match value.as_str() {
                Some("allow") => false,
                Some("ask") => true,
                _ => return Err(corrupt()),
            };
            let kind = crate::btcc::folder_rule_kind(key, ask).ok_or_else(corrupt)?;
            let owner = (!ask && scope == "conversation").then(|| owner.to_owned());
            let effect = if ask { "ask" } else { "allow" };
            Ok(crate::btcc::PermissionRuleRow::new(
                effect,
                kind,
                pattern.to_owned(),
                owner,
                now.to_owned(),
            ))
        })
        .collect()
}

fn check_allow_scope(
    current: &AuthorityRecord,
    input: &AuthorityDecisionInput,
    normalized: &serde_json::Value,
) -> AuthorityResult<RuleScopes> {
    let operation = super::projection::exact_approval(current, normalized).operation;
    let allow_conversation = operation.as_ref().and_then(|op| op.allow_conversation);
    let (prefixes, folders) = operation
        .map(|mut op| (op.rule_prefixes.take(), folder_grant(op)))
        .unwrap_or_default();
    if input.allow_scope.as_deref() == Some("always")
        && prefixes.is_none()
        && (folders.is_empty() || input.action != "allow")
    {
        return Err(AuthorityError::policy("rule_scope_invalid"));
    }
    if input.allow_scope.as_deref() == Some("site")
        && !matches!(
            normalized
                .get("allow_site")
                .and_then(serde_json::Value::as_str),
            Some("signed_in" | "payment")
        )
    {
        return Err(AuthorityError::policy("site_scope_invalid"));
    }
    if input.allow_scope.as_deref() == Some("conversation") && allow_conversation == Some(false) {
        return Err(AuthorityError::policy("browser_confirm_once_required"));
    }
    Ok((prefixes, folders))
}
