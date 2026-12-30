//! Report blocks are stored by Butler and displayed by the conversation clients.

use serde::{Deserialize, Serialize};

pub const REPORT_BLOCK_SCHEMA: &str = include_str!("report-block.schema.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportBlock {
    pub r#type: String,
    pub summary: String,
    pub groups: Vec<ReportGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportGroup {
    pub key: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub omitted: Option<u64>,
    pub items: Vec<ReportItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportItem {
    pub id: String,
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tone: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<ReportProgress>,
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<ReportRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportRef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ask_session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub epic_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReportProgress {
    pub value: u64,
    pub max: u64,
}

pub fn fallback_text(report: &ReportBlock, omitted: impl Fn(u64) -> String) -> String {
    let mut output = escaped(&report.summary, true);
    for group in &report.groups {
        let mut items = group
            .items
            .iter()
            .filter(|item| item.kind != "place")
            .peekable();
        if items.peek().is_none() {
            continue;
        }
        output.push_str("\n\n");
        output.push_str(&escaped(&group.title, false));
        for item in items {
            output.push_str("\n- ");
            output.push_str(&escaped(&item.title, false));
            let state = item
                .state
                .as_ref()
                .map(|state| escaped(state, false))
                .or_else(|| {
                    item.progress
                        .as_ref()
                        .map(|progress| format!("{} / {}", progress.value, progress.max))
                });
            if let Some(state) = state.filter(|state| !state.is_empty()) {
                output.push_str(" · ");
                output.push_str(&state);
            }
            if let Some(text) = item.text.as_deref().filter(|text| !text.is_empty()) {
                output.push_str(": ");
                output.push_str(&escaped(text, false));
            }
        }
        if let Some(count) = group.omitted {
            output.push('\n');
            output.push_str(&omitted(count));
        }
    }
    output
}

fn escaped(value: &str, keep_lines: bool) -> String {
    let mut output = String::new();
    let mut in_break = false;
    let mut line_start = true;
    let mut number = false;
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        if matches!(character, '\n' | '\r') {
            if keep_lines {
                output.push(character);
            } else if !in_break {
                output.push(' ');
            }
            in_break = true;
            line_start = true;
            number = false;
            continue;
        }
        in_break = false;
        let ordered = number
            && matches!(character, '.' | ')')
            && characters.peek().is_none_or(|next| next.is_whitespace());
        if "\\`*_[]<>|~".contains(character)
            || (line_start && matches!(character, '#' | '-' | '+'))
            || ordered
        {
            output.push('\\');
        }
        output.push(character);
        number = (line_start || number) && character.is_ascii_digit();
        line_start = false;
    }
    output
}
