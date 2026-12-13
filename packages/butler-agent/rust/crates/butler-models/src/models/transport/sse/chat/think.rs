//! Splits streamed chat content into a `<think>` block that opens it
//! (reasoning) and the answer after it, as chunks arrive. Only a block that
//! opens the content is reasoning; later `<think>` text is answer.
use crate::models::reasoning_text::{THINK_CLOSE, THINK_OPEN};

#[derive(Default)]
pub(super) struct ThinkSplit {
    state: State,
    /// Text that may still turn out to be a tag: a `<think>` prefix at the
    /// start, or a `</think>` prefix inside the block.
    held: String,
}

#[derive(Default, Clone, Copy)]
enum State {
    #[default]
    Start,
    Think,
    /// After `</think>`: whitespace before the answer is not answer.
    AfterThink,
    Answer,
}

impl ThinkSplit {
    /// Takes one content chunk; returns the (reasoning, answer) it releases.
    pub(super) fn push(&mut self, chunk: &str) -> (String, String) {
        let mut input = std::mem::take(&mut self.held) + chunk;
        let mut reasoning = String::new();
        loop {
            match self.state {
                State::Start => {
                    let trimmed = input.trim_start();
                    if let Some(rest) = trimmed.strip_prefix(THINK_OPEN) {
                        input = rest.to_owned();
                        self.state = State::Think;
                    } else if THINK_OPEN.starts_with(trimmed) {
                        self.held = input;
                        return (reasoning, String::new());
                    } else {
                        self.state = State::Answer;
                    }
                }
                State::Think => {
                    if let Some((thought, rest)) = input.split_once(THINK_CLOSE) {
                        reasoning.push_str(thought);
                        input = rest.to_owned();
                        self.state = State::AfterThink;
                        continue;
                    }
                    let keep = (1..THINK_CLOSE.len())
                        .rev()
                        .find(|&n| input.ends_with(&THINK_CLOSE[..n]))
                        .unwrap_or(0);
                    self.held = input.split_off(input.len() - keep);
                    reasoning.push_str(&input);
                    return (reasoning, String::new());
                }
                State::AfterThink => {
                    let answer = input.trim_start();
                    if answer.is_empty() {
                        return (reasoning, String::new());
                    }
                    input = answer.to_owned();
                    self.state = State::Answer;
                }
                State::Answer => return (reasoning, input),
            }
        }
    }

    /// The end of the stream: held text is released, a `<think>` prefix as
    /// answer and a partial `</think>` as reasoning.
    pub(super) fn finish(&mut self) -> (String, String) {
        let held = std::mem::take(&mut self.held);
        match self.state {
            State::Think => (held, String::new()),
            _ => (String::new(), held),
        }
    }
}
