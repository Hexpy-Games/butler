//! Accepted top-level Project Ledger Plan projection for Guided Turns.

/// An accepted Project Ledger plan a turn is bound to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectLedgerPlan {
    pub id: String,
    pub title: String,
    pub status: String,
    pub body: String,
    pub path: Option<String>,
}

/// A Project Ledger plan record as read from the ledger.
#[derive(Clone, Debug)]
pub struct ProjectLedgerPlanInput {
    pub id: String,
    pub title: String,
    pub status: String,
    pub body: Option<String>,
    pub path: Option<String>,
}

/// The plan when it is the expected, active, non-empty plan.
pub fn accepted_project_plan(
    input: &ProjectLedgerPlanInput,
    expected_id: &str,
) -> Option<ProjectLedgerPlan> {
    let id = butler_core::public_text::trim_js_whitespace(&input.id);
    let title = butler_core::public_text::trim_js_whitespace(&input.title);
    let body = butler_core::public_text::trim_js_whitespace(input.body.as_deref()?);
    let status = butler_core::public_text::trim_js_whitespace(&input.status);
    if id != expected_id || title.is_empty() || body.is_empty() {
        return None;
    }
    let status = if status.is_empty() { "draft" } else { status };
    if status != "active" {
        return None;
    }
    Some(ProjectLedgerPlan {
        id: id.to_owned(),
        title: title.to_owned(),
        status: status.to_owned(),
        body: body.to_owned(),
        path: input
            .path
            .as_deref()
            .map(butler_core::public_text::trim_js_whitespace)
            .filter(|path| !path.is_empty())
            .map(str::to_owned),
    })
}

/// The plan as prompt text.
pub fn render_accepted_project_plan(plan: &ProjectLedgerPlan) -> String {
    format!(
        "Accepted Project Ledger Plan:\n- id: {}\n- title: {}\n- status: active\n\n{}",
        plan.id, plan.title, plan.body
    )
}
