use rusqlite::{Connection, OptionalExtension};

use crate::btcc::AccessMode;
use crate::btcc::authority::contracts::{
    AuthorityAdmissionInput, AuthorityRecord, AuthorityRepository, AuthorityResult, DecisionWrite,
    OutcomeWrite,
};
use crate::btcc::{AuthorityError, ScheduleRunContext, outside_run};

use super::{close, query, write};

pub(crate) struct SqliteAuthorityRepository<'a> {
    db: &'a mut Connection,
}
impl<'a> SqliteAuthorityRepository<'a> {
    pub(crate) fn new(db: &'a mut Connection) -> Self {
        Self { db }
    }
}
impl AuthorityRepository for SqliteAuthorityRepository<'_> {
    fn add_permission_rule(&mut self, row: &crate::btcc::PermissionRuleRow) -> AuthorityResult<()> {
        write::add_permission_rule(self.db, row)
    }
    fn revoke_permission_rule(&mut self, id: &str, now: &str) -> AuthorityResult<()> {
        write::revoke_permission_rule(self.db, id, now)
    }
    fn has_permission(&mut self, grant_ref: &str) -> AuthorityResult<bool> {
        query::has_permission(self.db, grant_ref)
    }
    fn revoke_permissions(
        &mut self,
        grants: &[(String, String)],
        now: &str,
    ) -> AuthorityResult<()> {
        write::revoke_permissions(self.db, grants, now)
    }
    fn revoke_permission(
        &mut self,
        owner: &str,
        grant_ref: &str,
        now: &str,
    ) -> AuthorityResult<()> {
        write::revoke_permission(self.db, owner, grant_ref, now)
    }
    fn find_identity(&mut self, sha: &str) -> AuthorityResult<Option<AuthorityRecord>> {
        query::find(self.db, "identity_sha256", sha)
    }
    fn has_open_question(&mut self, owner: &str) -> AuthorityResult<bool> {
        Ok(query::list_pending(self.db, owner)?
            .iter()
            .any(|r| r.capability == "ask_user"))
    }
    fn find_slot(
        &mut self,
        input: &AuthorityAdmissionInput,
        generation: i64,
    ) -> AuthorityResult<Option<AuthorityRecord>> {
        query::find_slot(self.db, input, generation)
    }
    fn has_turn_grant(
        &mut self,
        input: &AuthorityAdmissionInput,
        key: &str,
    ) -> AuthorityResult<bool> {
        query::has_turn_grant(self.db, input, key)
    }
    fn insert(
        &mut self,
        record: &AuthorityRecord,
        mode: &AccessMode,
        turn_grant_key: Option<&str>,
    ) -> AuthorityResult<()> {
        write::insert(self.db, record, mode, turn_grant_key)
    }
    fn find_ref(&mut self, request_ref: &str) -> AuthorityResult<Option<AuthorityRecord>> {
        query::find(self.db, "request_ref", request_ref)
    }
    fn decide(&mut self, write: DecisionWrite) -> AuthorityResult<Option<AuthorityRecord>> {
        // A decision is the recovery source for its reconstructible resume
        // queue entry. FULL syncs this commit (including the earlier message
        // and continuation) before either the HTTP reply or execution wake.
        // Keep this on the serialized writer and restore its normal policy on
        // every error path; no checkpoint or unrelated file sync is needed.
        let synchronous: i64 = self
            .db
            .pragma_query_value(None, "synchronous", |row| row.get(0))
            .map_err(query::sql)?;
        self.db
            .pragma_update(None, "synchronous", synchronous.max(2))
            .map_err(query::sql)?;
        let result =
            butler_platform::sqlite::with_fullfsync(self.db, |db| write::decide(db, write))
                .map_err(query::sql);
        let restored = self
            .db
            .pragma_update(None, "synchronous", synchronous)
            .map_err(query::sql);
        restored?;
        result?
    }
    fn settle_question_followup(&mut self, request_ref: &str) -> AuthorityResult<()> {
        write::settle_question_followup(self.db, request_ref)
    }
    fn settle_deferred_question(
        &mut self,
        owner: &str,
        request_ref: &str,
        receipt: &str,
        now: &str,
    ) -> AuthorityResult<()> {
        self.db
            .execute(
                super::pending_asks::DISMISS,
                rusqlite::params![request_ref, owner, receipt, now],
            )
            .map_err(query::sql)?;
        Ok(())
    }
    fn record_question_followup(
        &mut self,
        request_ref: &str,
        response: &str,
        now: &str,
    ) -> AuthorityResult<()> {
        write::record_question_followup(self.db, request_ref, response, now)
    }
    fn question_origin(
        &self,
        request_ref: &str,
    ) -> AuthorityResult<(Option<String>, Option<ScheduleRunContext>)> {
        let asked: Option<(String, String)> = self
            .db
            .query_row(
                "SELECT t.turn_id, t.context_json FROM btcc_authority_requests a \
                 JOIN btcc_turns t ON a.source_turn_id=t.turn_id WHERE a.request_ref=?1",
                [request_ref],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(query::sql)?;
        let Some((turn, context)) = asked else {
            return Ok((None, None));
        };
        let context = serde_json::from_str(&context).map_err(|error| {
            AuthorityError::storage("authority_context_json", error.to_string()).with_source(error)
        })?;
        Ok((Some(turn), outside_run(&context)))
    }
    fn claim_question_apply(&mut self, request_ref: &str) -> AuthorityResult<bool> {
        write::claim_question_apply(self.db, request_ref)
    }
    fn finish_question_apply(&mut self, request_ref: &str) -> AuthorityResult<()> {
        write::finish_question_apply(self.db, request_ref)
    }
    fn record_outcome(&mut self, write: OutcomeWrite) -> AuthorityResult<()> {
        write::record_outcome(self.db, &write)
    }
    fn close_self(&mut self, session: &str, reason: &str, now: &str) -> AuthorityResult<usize> {
        close::close_pending_self_session_requests(self.db, session, reason, now)
            .map_err(AuthorityError::from)
    }
}
