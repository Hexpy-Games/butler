//! Source Work receipt: public control facts only, copied from raw fields.

use butler_core::json::visit_raw_array;
use butler_turn::btcc::BtccError;

use super::{append_field, field};

pub(super) fn supports(name: &str) -> bool {
    crate::host::GuidedWorkTools::is_work_tool(name)
}

pub(super) fn project_raw(name: &str, raw: &str) -> Result<String, BtccError> {
    let mut preview = String::from("{\"tool_name\":");
    butler_core::json::write_string(name, &mut preview).map_err(|source| {
        BtccError::relayed(
            "guided_tool_provider_serialization_failed",
            "Provider result JSON unavailable",
        )
        .with_source(source)
    })?;
    for key in [
        "ok",
        "outside_content",
        "read_outside",
        "status",
        "authority_pending",
        "executed",
        "not_executed",
        "pending",
        "queued",
        "exit_code",
        "timed_out",
        "error",
        "context",
    ] {
        if let Some(value) = field(raw, key)? {
            append_field(&mut preview, key, value)?;
        }
    }
    if let Some(work) = field(raw, "work")?.filter(|raw| raw.trim().starts_with('{')) {
        let mut public = String::from("{");
        for key in [
            "work_id",
            "status",
            "current_stage",
            "execution_mode",
            "allowed_next_stages",
            "unresolved_action_keys",
            "completion_blockers",
            "latest_plan_review",
            "latest_result_review",
            "latest_completion_validation",
            "latest_disposition",
        ] {
            if let Some(value) = field(work, key)? {
                if public.len() > 1 {
                    public.push(',');
                }
                butler_core::json::write_string(key, &mut public).map_err(|source| {
                    BtccError::relayed(
                        "guided_tool_provider_serialization_failed",
                        "Provider result JSON unavailable",
                    )
                    .with_source(source)
                })?;
                public.push(':');
                public.push_str(value);
            }
        }
        let actions = public_actions(work)?;
        if public.len() > 1 {
            public.push(',');
        }
        public.push_str("\"actions\":");
        public.push_str(&actions);
        public.push('}');
        append_field(&mut preview, "work", &public)?;
    }
    preview.push('}');
    Ok(preview)
}

fn public_actions(work: &str) -> Result<String, BtccError> {
    let mut actions = String::from("[");
    if let Some(raw_actions) = field(work, "actions")?.filter(|raw| raw.trim().starts_with('[')) {
        visit_raw_array(raw_actions, |action| {
            if actions.len() > 1 {
                actions.push(',');
            }
            let mut selected = String::from("{");
            for key in ["action_key", "status"] {
                if let Some(value) =
                    field(action, key).map_err(butler_core::json::JsonError::callback)?
                {
                    if selected.len() > 1 {
                        selected.push(',');
                    }
                    butler_core::json::write_string(key, &mut selected)?;
                    selected.push(':');
                    selected.push_str(value);
                }
            }
            selected.push('}');
            actions.push_str(&selected);
            Ok(())
        })
        .map_err(|error| {
            BtccError::relayed(
                "guided_tool_provider_serialization_failed",
                error.to_string(),
            )
            .with_source(error)
        })?;
    }
    actions.push(']');
    Ok(actions)
}
