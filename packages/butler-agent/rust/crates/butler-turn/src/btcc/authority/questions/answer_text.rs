//! An answered card as later turns of the chat read it.
use super::{UserQuestionAnswer, UserQuestionResponse, UserQuestions};
use crate::conversation::AnswerText;

const HEADING: &str = "The user answered a question card:";

pub(in crate::btcc) fn answer_text(
    questions: &UserQuestions,
    answers: &[UserQuestionAnswer],
) -> AnswerText {
    let lines = questions
        .questions
        .iter()
        .enumerate()
        .filter_map(|(index, question)| {
            let answer = answers.iter().find(|answer| answer.id == question.id)?;
            let values = if answer.skipped {
                "skipped".into()
            } else {
                answer
                    .selected
                    .iter()
                    .filter_map(|id| question.options.iter().position(|option| &option.id == id))
                    .map(|option| format!("option {}", option + 1))
                    .chain(answer.custom.clone())
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            Some(format!("Question {}: {values}", index + 1))
        });
    AnswerText {
        shown: format!("{HEADING}\n{}", questions.shown_text(answers)),
        answer_only: std::iter::once(HEADING.to_owned())
            .chain(lines)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// The [`AnswerText::answer_only`] of a later answer's message, whose last two
/// lines are the questions and the response.
pub(in crate::btcc) fn question_followup_answer(message: &str) -> Option<String> {
    let mut lines = message.lines().rev();
    let Ok(UserQuestionResponse::Answered { answers }) = serde_json::from_str(lines.next()?) else {
        return None;
    };
    let questions: UserQuestions = serde_json::from_str(lines.next()?).ok()?;
    questions
        .questions
        .iter()
        .any(|question| answers.iter().any(|answer| answer.id == question.id))
        .then(|| answer_text(&questions, &answers).answer_only)
}

pub(in crate::btcc) fn question_followup_text(message: &str, include_question: bool) -> String {
    let mut lines = message.lines().rev();
    let answers = match serde_json::from_str(lines.next().unwrap_or_default()) {
        Ok(UserQuestionResponse::Answered { answers }) => answers,
        _ => Vec::new(),
    };
    if include_question
        && let Ok(questions) = serde_json::from_str(lines.next().unwrap_or_default())
    {
        return UserQuestions::shown_text(&questions, &answers);
    }
    answers
        .into_iter()
        .filter_map(|answer| answer.custom)
        .collect::<Vec<_>>()
        .join("\n")
}
