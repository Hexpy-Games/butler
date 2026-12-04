//! Bounded source pages, model requests and revision-checked publication.
use super::usage::Usage;
use super::{
    PatternError, PatternInput, PatternInputSource, PatternRepository, ensure_active, merge, prompt,
};
use butler_models::models::{
    ProviderPromptLifecycle, ProviderPromptPort, ProviderPromptRequest, ReasoningEffort,
};
use chrono::{DateTime, Duration, Utc};
use serde_json::{Map, Value};
use std::{path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;

/// Extraction calls per run. The cursor is committed per page, so the rest waits for the next run.
const MAX_PAGES_PER_RUN: usize = 5;

/// Consolidation-owned extraction with incremental, revision-checked publication.
pub struct PatternExtractionService {
    root: PathBuf,
    repository: PatternRepository,
    provider: Arc<dyn ProviderPromptPort>,
    source: Arc<dyn PatternInputSource>,
}
#[derive(Default)]
struct Metrics {
    scanned: usize,
    pages: usize,
    created: u64,
    updated: u64,
    dropped: u64,
    bundle: Option<String>,
    candidates: usize,
    usage: Usage,
}
struct Call<'a> {
    model: &'a str,
    reasoning: ReasoningEffort,
    instructions: &'a str,
    scope: String,
}
impl Metrics {
    fn view(self, enabled: bool, patterns: usize) -> Map<String, Value> {
        butler_core::json::json_object!({"learning_enabled":enabled,"scanned_event_count":self.scanned,
            "page_count":self.pages,"created_count":self.created,"updated_count":self.updated,
            "dropped_update_count":self.dropped,"pattern_count":patterns,"proposal_bundle_id":self.bundle,
            "proposal_candidate_count":self.candidates,"model_usage":self.usage.summary(),"raw_text_included":false})
    }
}
impl PatternExtractionService {
    /// Compose existing ports; construction performs no work.
    pub fn new(
        root: PathBuf,
        repository: PatternRepository,
        provider: Arc<dyn ProviderPromptPort>,
        source: Arc<dyn PatternInputSource>,
    ) -> Self {
        Self {
            root,
            repository,
            provider,
            source,
        }
    }
    /// The same repository used by explicit user actions.
    pub fn repository(&self) -> &PatternRepository {
        &self.repository
    }
    /// Extract up to `MAX_PAGES_PER_RUN` unread pages, then ask once for eligible proposals.
    pub async fn extract(
        &self,
        run_id: &str,
        now: DateTime<Utc>,
        token: &CancellationToken,
    ) -> Result<Map<String, Value>, PatternError> {
        ensure_active(token)?;
        let Some(depth) = self.source.learning_depth().await? else {
            return Ok(Metrics::default().view(false, 0));
        };
        let mut input = self.source.settings().await?;
        input.learning_depth = depth;
        let mut store = self.repository.load().await?;
        let since = store.cursor.unwrap_or(now - Duration::days(28));
        let initial_offset = store.cursor_offset;
        let mut metrics = Metrics::default();
        while metrics.pages < MAX_PAGES_PER_RUN {
            ensure_active(token)?;
            let page = self
                .source
                .page(since, initial_offset + metrics.scanned)
                .await?;
            if page.is_empty() {
                break;
            }
            let reply = self
                .ask(
                    &Call {
                        model: &input.model,
                        reasoning: input.reasoning,
                        instructions: prompt::PATTERN_INSTRUCTIONS,
                        scope: format!("cognition:{run_id}:pattern_extraction:{}", metrics.pages),
                    },
                    prompt::prompt(&input, &store, &page, now),
                    token,
                    &mut metrics,
                )
                .await?;
            let updates = merge::reply(&reply, "updates")?;
            let count = merge::merge(&mut store, &page, updates, now);
            metrics.created += count.created;
            metrics.updated += count.updated;
            metrics.dropped += count.dropped;
            metrics.scanned += page.len();
            metrics.pages += 1;
            let cursor = page.last().map(|e| e.created_at);
            let boundary_count = page
                .iter()
                .rev()
                .take_while(|e| Some(e.created_at) == cursor)
                .count();
            store.cursor_offset = if cursor == store.cursor {
                store.cursor_offset + boundary_count
            } else {
                boundary_count
            };
            store.cursor = cursor;
            self.commit(&store, token).await?;
            store.revision += 1;
        }
        if input.level != "off"
            && !store.bundles.iter().any(|b| b.run_id == run_id)
            && let Some((model, reasoning)) = input.suggestion_model.clone()
        {
            self.propose(
                &input,
                &mut store,
                Call {
                    model: &model,
                    reasoning,
                    instructions: crate::cognition::suggestions::SUGGESTION_INSTRUCTIONS,
                    scope: format!("cognition:{run_id}:pattern_proposal"),
                },
                (run_id, now, token, &mut metrics),
            )
            .await?;
        }
        Ok(metrics.view(true, store.patterns.len()))
    }
    async fn propose(
        &self,
        input: &PatternInput,
        store: &mut super::PatternStore,
        mut call: Call<'_>,
        (run_id, now, token, metrics): (&str, DateTime<Utc>, &CancellationToken, &mut Metrics),
    ) -> Result<(), PatternError> {
        let context = self
            .source
            .suggestion_context(run_id, &input.locale, now)
            .await?;
        let reply = self
            .ask(
                &call,
                prompt::proposal_prompt(input, store, &context, now),
                token,
                metrics,
            )
            .await?;
        let places = super::route::Places::from_context(&context);
        let candidates = merge::candidates(
            store,
            merge::reply(&reply, "candidates")?,
            &input.level,
            input.research_enabled,
            &places,
        );
        if candidates.is_empty() {
            return Ok(());
        }
        let items: Vec<_> = candidates.iter().map(|(_, item)| item.clone()).collect();
        call.scope = format!("cognition:{run_id}:pattern_proposal_review");
        let review = crate::cognition::suggestions::review_prompt_with(
            "pattern_proposal_review",
            &input.locale,
            now,
            &context,
            &items,
            prompt::PROPOSAL_REVIEW_RULES,
        );
        let reply = self.ask(&call, review, token, metrics).await?;
        let kept = crate::cognition::suggestions::kept(&reply).ok_or(PatternError::InvalidReply)?;
        let kept = candidates
            .into_iter()
            .map(|(c, _)| c)
            .filter(|c| kept.contains(&c.pattern_id))
            .collect();
        metrics.bundle = merge::bundle(store, kept, run_id, &input.level, now);
        if metrics.bundle.is_some() {
            metrics.candidates = store.bundles.last().map_or(0, |b| b.candidates.len());
            self.commit(store, token).await?;
        }
        Ok(())
    }
    async fn commit(
        &self,
        store: &super::PatternStore,
        token: &CancellationToken,
    ) -> Result<(), PatternError> {
        ensure_active(token)?;
        if self.source.learning_depth().await?.is_none() {
            return Err(PatternError::Cancelled);
        }
        self.repository
            .commit(store.clone(), store.revision, token)
            .await
    }
    async fn ask(
        &self,
        call: &Call<'_>,
        prompt: String,
        token: &CancellationToken,
        metrics: &mut Metrics,
    ) -> Result<String, PatternError> {
        ensure_active(token)?;
        let root = self.root.to_string_lossy();
        let response = self
            .provider
            .run_prompt(
                ProviderPromptRequest {
                    prompt: &prompt,
                    model: Some(call.model),
                    reasoning_effort: Some(&call.reasoning),
                    instructions: Some(call.instructions),
                    response_format: None,
                    cache_scope: Some(&call.scope),
                    cache_boundary: None,
                    cancellation: token.clone(),
                    attachments: &[],
                    butler_data: Some(&root),
                    usage_attribution: Some(
                        &butler_models::models::PromptUsageAttribution::for_phase(
                            "pattern_extraction",
                        ),
                    ),
                    stream_observer: None,
                    provider_retry_attempts: None,
                },
                ProviderPromptLifecycle::none(),
            )
            .await
            .map_err(PatternError::port)?;
        ensure_active(token)?;
        metrics.usage.push(call.model, response.usage.as_ref());
        Ok(response.text)
    }
}
