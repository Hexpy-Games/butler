//! When a project's answers are asked for again, and what is kept of them.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{GitHosting, Key, until_cancelled};
use crate::workspace::git_hosting::{
    Answer, Ask, Compared, Fact, Failure, Host, PullState, Repository, Target, rules,
};

/// The least time between the starts of two refreshes of one project.
const INTERVAL: Duration = Duration::from_secs(10);
const TARGET_LIMIT: usize = 200;
const BATCH: usize = 100;

#[derive(Default)]
pub(super) struct Lane {
    started: Option<Instant>,
    /// The start of the last refresh that ran to its end, and what it covered.
    finished: Option<(Instant, HashSet<Key>)>,
}

fn key(ask: &Ask) -> Key {
    (ask.repository.key(), ask.target.clone())
}

/// The head to compare with the default branch, when the answer alone does not
/// say where the work is.
fn compare_head(ask: &Ask, fact: &Fact) -> Option<String> {
    match (fact, &ask.target) {
        (Fact::Branch { tip, pulls, .. }, Target::Branch(name)) => {
            let linked_tip = ask.linked_tip.as_deref();
            match rules::applied(ask.linked_at, linked_tip, tip.as_deref(), pulls) {
                None if tip.is_some() => Some(name.clone()),
                None => ask.pushed_tip.clone(),
                Some(pull) => (pull.state == PullState::Closed).then(|| pull.head.clone()),
            }
        }
        (
            Fact::Commit {
                exists: true,
                merged_pull: false,
                ..
            },
            Target::Commit(id),
        ) => Some(id.clone()),
        _ => None,
    }
}

impl GitHosting {
    /// Brings a project's answers up to date, at most once per interval; one
    /// refresh that starts after this call serves the callers whose targets it
    /// covers.
    pub async fn refresh(&self, project: &str, asks: &[Ask], period: &CancellationToken) {
        let run = period.child_token();
        let _stop = run.clone().drop_guard();
        let work = self.refresh_in_turn(project, asks, period, run);
        until_cancelled(period, work).await;
    }

    async fn refresh_in_turn(
        &self,
        project: &str,
        asks: &[Ask],
        period: &CancellationToken,
        run: CancellationToken,
    ) {
        let arrived = Instant::now();
        let own: HashSet<Key> = asks.iter().map(key).collect();
        let lane = self
            .inner
            .lanes
            .lock()
            .entry(project.to_owned())
            .or_default()
            .clone();
        let mut lane = lane.lock().await;
        if let Some((start, covered)) = &lane.finished
            && *start >= arrived
            && own.is_subset(covered)
        {
            return;
        }
        if let Some(start) = lane.started {
            tokio::time::sleep_until(start + INTERVAL).await;
        }
        let start = Instant::now();
        lane.started = Some(start);
        self.ask(project, asks, period, &run).await;
        if !period.is_cancelled() && !run.is_cancelled() {
            lane.finished = Some((start, own));
        }
    }

    async fn ask(
        &self,
        project: &str,
        asks: &[Ask],
        period: &CancellationToken,
        run: &CancellationToken,
    ) {
        let chosen = self.choose(project, asks, period);
        if chosen.is_empty() {
            self.clear_problem(project, period);
        }
        for host in &self.inner.hosts {
            let own: Vec<&Ask> = chosen
                .iter()
                .copied()
                .filter(|ask| ask.repository.host == host.name())
                .collect();
            if own.is_empty() {
                continue;
            }
            let answered = self
                .ask_host(project, host.as_ref(), &own, asks, period, run)
                .await;
            if let Err(failure) = answered {
                let mut state = self.inner.state.lock();
                if !period.is_cancelled() {
                    state
                        .projects
                        .entry(project.to_owned())
                        .or_default()
                        .problem = Some(failure);
                }
            }
        }
    }

    /// Drops what is no longer linked and picks what to ask about now.
    fn choose<'a>(
        &self,
        project: &str,
        asks: &'a [Ask],
        period: &CancellationToken,
    ) -> Vec<&'a Ask> {
        let linked: HashSet<Key> = asks.iter().map(key).collect();
        let repositories: HashSet<&String> = linked.iter().map(|(repo, _)| repo).collect();
        let mut state = self.inner.state.lock();
        if period.is_cancelled() {
            return Vec::new();
        }
        let state = &mut *state;
        let held = state.projects.entry(project.to_owned()).or_default();
        let before = (held.facts.len(), held.invisible.len());
        Arc::make_mut(&mut held.facts).retain(|key, _| linked.contains(key));
        Arc::make_mut(&mut held.invisible).retain(|repo| repositories.contains(repo));
        Arc::make_mut(&mut held.tried).retain(|key| linked.contains(key));
        held.asked.retain(|key, _| linked.contains(key));
        if before != (held.facts.len(), held.invisible.len()) {
            state.counter += 1;
            held.generation = state.counter;
        }
        let mut seen = HashSet::new();
        let mut chosen: Vec<&Ask> = asks
            .iter()
            .filter(|ask| seen.insert(key(ask)))
            .filter(|ask| {
                !matches!(held.facts.get(&key(ask)), Some(Fact::Pull(Some(pull)))
                    if pull.state == PullState::Merged)
            })
            .collect();
        chosen.sort_by_key(|ask| held.asked.get(&key(ask)).copied());
        chosen.truncate(TARGET_LIMIT);
        state.counter += 1;
        for ask in &chosen {
            held.asked.insert(key(ask), state.counter);
        }
        chosen
    }

    /// Reads the chosen targets, then compares those that need it. An answer
    /// that needs a comparison replaces the old one only with its comparison.
    async fn ask_host(
        &self,
        project: &str,
        host: &dyn Host,
        chosen: &[&Ask],
        asks: &[Ask],
        period: &CancellationToken,
        run: &CancellationToken,
    ) -> Result<(), Failure> {
        let mut waiting: Vec<(&Ask, Fact, String)> = Vec::new();
        for batch in chosen.chunks(BATCH) {
            let targets: Vec<(Repository, Target)> = batch
                .iter()
                .map(|ask| (ask.repository.clone(), ask.target.clone()))
                .collect();
            self.gate(host, period).await?;
            let reply = host.read(&targets, run.clone()).await;
            let sent: Vec<Key> = batch.iter().map(|ask| key(ask)).collect();
            let answers = match self.settle(host, reply) {
                Ok(answers) => answers,
                Err(failure) => {
                    self.mark_tried(project, period, sent);
                    return Err(failure);
                }
            };
            let mut complete = Vec::new();
            for (ask, answer) in batch.iter().zip(answers) {
                let Some(answer) = answer else {
                    continue;
                };
                let head = match &answer {
                    Answer::Fact(fact) => asks
                        .iter()
                        .filter(|other| key(other) == key(ask))
                        .find_map(|other| compare_head(other, fact)),
                    Answer::NoAccess => None,
                };
                match (answer, head) {
                    (Answer::Fact(fact), Some(head)) => waiting.push((ask, fact, head)),
                    (answer, _) => complete.push((key(ask), answer)),
                }
            }
            self.store(project, period, complete, sent);
        }
        for batch in waiting.chunks(BATCH) {
            let heads: Vec<(Repository, String)> = batch
                .iter()
                .map(|(ask, _, head)| (ask.repository.clone(), head.clone()))
                .collect();
            self.gate(host, period).await?;
            let reply = host.compare(&heads, run.clone()).await;
            let complete = batch
                .iter()
                .zip(self.settle(host, reply)?)
                .filter_map(|((ask, fact, _), compared)| {
                    let Compared::Ahead(answer) = compared else {
                        return None;
                    };
                    let mut fact = fact.clone();
                    if let Fact::Branch { ahead, .. } | Fact::Commit { ahead, .. } = &mut fact {
                        *ahead = answer;
                    }
                    Some((key(ask), Answer::Fact(fact)))
                })
                .collect();
            self.store(project, period, complete, Vec::new());
        }
        Ok(())
    }

    fn mark_tried(&self, project: &str, period: &CancellationToken, sent: Vec<Key>) {
        let mut state = self.inner.state.lock();
        if period.is_cancelled() {
            return;
        }
        let held = state.projects.entry(project.to_owned()).or_default();
        Arc::make_mut(&mut held.tried).extend(sent);
    }

    /// Keeps answers; a request succeeded, so the last problem is over.
    fn store(
        &self,
        project: &str,
        period: &CancellationToken,
        answers: Vec<(Key, Answer)>,
        sent: Vec<Key>,
    ) {
        let mut state = self.inner.state.lock();
        if period.is_cancelled() {
            return;
        }
        let state = &mut *state;
        let held = state.projects.entry(project.to_owned()).or_default();
        held.problem = None;
        Arc::make_mut(&mut held.tried).extend(sent);
        let mut changed = false;
        for (key, answer) in answers {
            match answer {
                Answer::Fact(fact) => {
                    if held.invisible.contains(&key.0) {
                        Arc::make_mut(&mut held.invisible).remove(&key.0);
                        changed = true;
                    }
                    if held.facts.get(&key) != Some(&fact) {
                        Arc::make_mut(&mut held.facts).insert(key, fact);
                        changed = true;
                    }
                }
                Answer::NoAccess => {
                    if !held.invisible.contains(&key.0) {
                        Arc::make_mut(&mut held.facts).retain(|(repo, _), _| *repo != key.0);
                        Arc::make_mut(&mut held.invisible).insert(key.0);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            state.counter += 1;
            held.generation = state.counter;
        }
    }
}
