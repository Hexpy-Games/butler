use std::collections::{BTreeMap, BTreeSet};

/// How often the same feedback may come back with nothing new before the turn ends.
const MAX_REPEATS: u32 = 5;

// How many different results of one call may count as new: polling once a minute for over an hour still goes on.
const MAX_CHANGED_RESULTS: usize = 100;

#[derive(Default)]
pub(super) struct Stall {
    repeats: BTreeMap<String, (u32, u32)>,
    results: BTreeMap<String, BTreeSet<String>>,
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

    /// A new result advances the turn if it succeeds or the call had a result before.
    pub(super) fn observed(&mut self, call: String, result: String, ok: bool) {
        let results = self.results.entry(call).or_default();
        let previously_observed = !results.is_empty();
        if results.len() < MAX_CHANGED_RESULTS
            && results.insert(result)
            && (ok || previously_observed)
        {
            self.advanced();
        }
    }

    /// Clears the repeat count for one resolved feedback identity.
    pub(super) fn resolved(&mut self, identity: &str) {
        self.repeats.remove(&crate::btcc::digest_identity(identity));
    }

    pub(super) fn advanced(&mut self) {
        self.repeats.clear();
        self.refused_answer = None;
    }

    pub(super) fn reached(&self) -> bool {
        self.repeats.values().any(|&(_, count)| count > MAX_REPEATS)
    }
}
