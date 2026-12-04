use crate::cognition::{CognitionCode, CognitionResult};

use super::{FeedbackStore, LessonFile};

const MAX_BYTES: usize = 6_000;

/// The text of the lessons delivered to turns in one scope, newest support first.
pub fn delivered_text(store: &FeedbackStore, scope: &str) -> CognitionResult<Option<String>> {
    let Some(mut file) = store.read_json::<LessonFile>(&format!("lessons/{scope}.json"))? else {
        butler_core::diagnostic!("{}", CognitionCode::CognitionFeedbackReadFailed);
        return Ok(None);
    };
    file.items
        .retain(|lesson| lesson.state == "active" && lesson.arm.as_deref() == Some("delivered"));
    file.items.sort_unstable_by(|a, b| {
        b.last_supported
            .cmp(&a.last_supported)
            .then_with(|| a.id.cmp(&b.id))
    });
    let mut text = String::new();
    for lesson in file.items {
        let mut rendered = format!("When: {}\nDo: {}", lesson.when, lesson.action);
        if !lesson.example.is_empty() {
            rendered.push_str("\nExample: ");
            rendered.push_str(&lesson.example);
        }
        let separator = if text.is_empty() { "" } else { "\n\n" };
        if text.len() + separator.len() + rendered.len() > MAX_BYTES {
            break;
        }
        text.push_str(separator);
        text.push_str(&rendered);
    }
    Ok((!text.is_empty()).then_some(text))
}
