//! Read-only authority queries share one fresh committed WAL snapshot.
use super::query;
use crate::btcc::authority::contracts::{
    AuthorityRecord, AuthorityResult, AuthorityResumeSource, ConversationPermission,
    PermissionSource,
};
use rusqlite::Connection;

pub(crate) struct SqliteAuthorityReader<'a> {
    db: &'a Connection,
}

impl<'a> SqliteAuthorityReader<'a> {
    pub(crate) fn new(db: &'a Connection) -> Self {
        Self { db }
    }
    pub(crate) fn retains_approval_claim(&self, turn_id: &str) -> AuthorityResult<bool> {
        query::retains_approval_claim(self.db, turn_id)
    }
    pub(crate) fn stop_confirmed(&self, turn_id: &str) -> AuthorityResult<bool> {
        query::stop_confirmed(self.db, turn_id)
    }
    /// Whether the user allowed exactly this line here since a rule that covers it was made;
    /// a line from before a revoked rule was made again does not count.
    pub(crate) fn line_allowed(&self, owner: &str, command: &str) -> AuthorityResult<bool> {
        self.db
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM btcc_authority_requests r JOIN btcc_permission_rules p
                  ON p.revoked_at IS NULL AND p.effect='allow' AND p.kind='command_prefix'
                  AND (p.owner_session_id IS NULL OR p.owner_session_id=r.owner_session_id)
                  AND p.created_at<=r.updated_at
                  AND substr(ltrim(?2,char(9,10,13,32)),1,length(p.pattern))=p.pattern
                  WHERE r.owner_session_id=?1 AND r.decision='allowed' AND r.capability='run_command'
                  AND json_extract(r.normalized_input_json,'$.command')=?2)",
            )
            .map_err(query::sql)?
            .query_row([owner, command], |row| row.get(0))
            .map_err(query::sql)
    }
    pub(crate) fn permission_rules(
        &self,
        owner: Option<Option<&str>>,
    ) -> AuthorityResult<Vec<crate::btcc::PermissionRuleRow>> {
        query::permission_rules(self.db, owner)
    }
    pub(crate) fn list_pending(&self, owner: &str) -> AuthorityResult<Vec<AuthorityRecord>> {
        query::list_pending(self.db, owner)
    }
    pub(crate) fn list_decided(&self) -> AuthorityResult<Vec<AuthorityRecord>> {
        query::list_decided(self.db)
    }
    pub(crate) fn resume_source(
        &self,
        request_ref: &str,
    ) -> AuthorityResult<Option<AuthorityResumeSource>> {
        query::resume_source(self.db, request_ref)
    }
    pub(crate) fn live_sources(&self) -> AuthorityResult<Vec<(String, String)>> {
        query::live_sources(self.db)
    }
    pub(crate) fn waiting_source_sessions(&self) -> AuthorityResult<Vec<String>> {
        query::waiting_source_sessions(self.db)
    }
    pub(crate) fn attention_owners(
        &self,
        owners: &[String],
    ) -> AuthorityResult<Vec<(String, bool)>> {
        query::attention_owners(self.db, owners)
    }
    pub(crate) fn list_permissions(
        &self,
        owner: &str,
    ) -> AuthorityResult<Vec<ConversationPermission>> {
        query::list_permissions(self.db, owner)
    }
    pub(crate) fn list_all_permissions(&self) -> AuthorityResult<Vec<ConversationPermission>> {
        query::list_all_permissions(self.db)
    }
    pub(crate) fn permission_records(&self, owner: &str) -> AuthorityResult<Vec<AuthorityRecord>> {
        query::permission_records(self.db, owner)
    }
    pub(crate) fn permission_projection_records(
        &self,
        owners: &[String],
        visit: &mut dyn FnMut(PermissionSource<'_>) -> AuthorityResult<()>,
    ) -> AuthorityResult<()> {
        query::permission_projection_records(self.db, owners, visit)
    }
}
