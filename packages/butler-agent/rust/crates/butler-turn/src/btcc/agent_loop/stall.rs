use std::collections::{BTreeMap, BTreeSet};

/// How often the same feedback may come back with nothing new before the turn ends.
const MAX_REPEATS: u32 = 5;

#[derive(Default)]
pub(super) struct Stall {
    repeats: BTreeMap<String, (u32, u32)>,
    results: BTreeSet<String>,
    /// The last answer a review sent back, delivered if the turn ends without a better one.
    pub refused_answer: Option<String>,
}

impl Stall {
    pub(super) fn repeated(&mut self, key: &str, iteration: u32) {
        self.repeats
            .entry(key.to_owned())
            .and_modify(|(last, count)| {
                if *last != iteration {
                    *last = iteration;
                    *count = count.saturating_add(1);
                }
            })
            .or_insert((iteration, 1));
    }

    pub(super) fn succeeded(&mut self, call: String) {
        if self.results.insert(call) {
            self.advanced();
        }
    }

    pub(super) fn advanced(&mut self) {
        self.repeats.clear();
        self.refused_answer = None;
    }

    pub(super) fn reached(&self) -> bool {
        self.repeats.values().any(|&(_, count)| count > MAX_REPEATS)
    }
}
