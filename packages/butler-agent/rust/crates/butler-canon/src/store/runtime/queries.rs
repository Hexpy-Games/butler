//! Canon runtime reads. Kept public so the integrated schema can pin every plan.
/// The calls that are a Work's plan, checkpoint, review and disposition records,
/// as an SQL list. The turn store's purge keeps those of Work that stays.
#[macro_export]
macro_rules! work_record_tools {
    () => {
        "'replace_work_plan','record_work_checkpoint','record_work_review','record_work_disposition'"
    };
}

macro_rules! queries {
    ($($name:ident => $sql:expr),+ $(,)?) => {
        #[derive(Clone, Copy, Debug)]
        pub enum Query { $($name),+ }
        impl Query {
            pub const fn all() -> &'static [Self] { &[$(Self::$name),+] }
            pub const fn sql(self) -> &'static str { match self { $(Self::$name => $sql),+ } }
        }
    };
}
queries! {
    DeleteRunning => "SELECT EXISTS(SELECT 1 FROM canon_session_queue q WHERE q.epic_id=?1 AND q.state='running' AND ((q.turn_ended_at IS NULL AND q.hold_reason IS NULL AND q.admission IS NOT q.step_op_id) OR EXISTS(SELECT 1 FROM btcc_turns t INDEXED BY idx_btcc_worker_live_turns WHERE t.session_id=q.session_id AND t.semantic_state IN ('admitted','delivery_committed') AND (q.turn_ended_at IS NULL OR t.turn_id=q.step_turn_id)))) OR EXISTS(SELECT 1 FROM canon_step_cancellations WHERE epic_id=?1) OR EXISTS(SELECT 1 FROM canon_session_epics e JOIN btcc_turns t INDEXED BY idx_btcc_worker_live_turns ON t.session_id=e.session_id WHERE e.epic_id=?1 AND t.semantic_state IN ('admitted','delivery_committed') AND NOT EXISTS(SELECT 1 FROM canon_session_queue q WHERE q.session_id=e.session_id AND q.epic_id=e.epic_id AND ((q.hold_reason IS NOT NULL AND q.turn_ended_at IS NOT NULL) OR q.state IN ('done','removed'))))",
    InsertLink => "INSERT INTO canon_epic_work_links(epic_id,btcc_work_id,session_id,linked_at,linked_by) VALUES(?1,?2,?3,?4,?5) ON CONFLICT(btcc_work_id) DO NOTHING",
    AdvanceLabel => "UPDATE canon_epics SET canon_status=?2,canon_status_source='runtime',revision=revision+1,updated_at=?3 WHERE id=?1",
    AdvanceCursor => "INSERT INTO canon_cursors(name,value) VALUES(?1,?2) ON CONFLICT(name) DO UPDATE SET value=excluded.value",
    Link => "SELECT epic_id FROM canon_epic_work_links WHERE btcc_work_id=?1",
    Bound => "SELECT 1 FROM canon_session_epics WHERE session_id=?1 AND epic_id=?2",
    Cursor => "SELECT value FROM canon_cursors WHERE name=?1",
    Plans => "SELECT c.rowid,c.arguments_json,c.result_json,c.tool_name,c.status,t.session_id,t.semantic_state FROM btcc_guided_tool_calls c LEFT JOIN btcc_turns t ON t.turn_id=c.turn_id WHERE c.rowid>?1 ORDER BY c.rowid LIMIT 256",
    Feed => "SELECT seq,session_id FROM agent_task_graph_changes WHERE seq>?1 ORDER BY seq LIMIT 256",
    SessionEpics => "SELECT epic_id FROM canon_session_epics WHERE session_id=?1 UNION SELECT epic_id FROM canon_epic_work_links WHERE session_id=?1",
    Works => "SELECT w.*,l.epic_id,l.linked_at,l.reported_applied FROM canon_epic_work_links l JOIN btcc_guided_works w ON w.work_id=l.btcc_work_id WHERE l.epic_id=?1 ORDER BY l.linked_at,l.btcc_work_id",
    Applied => "UPDATE canon_epic_work_links SET reported_applied=1 WHERE btcc_work_id=?1 AND reported_applied=0",
    HistoryTurns => "SELECT DISTINCT turn_id FROM btcc_guided_turn_work_bindings INDEXED BY idx_btcc_guided_turn_work_history WHERE work_id=?1",
    HistoryCalls => concat!("SELECT rowid,arguments_json,result_json,tool_name,turn_id,finished_at FROM btcc_guided_tool_calls INDEXED BY idx_btcc_guided_tool_calls_turn WHERE turn_id=?1 AND status='completed' AND tool_name IN (", crate::work_record_tools!(), ") ORDER BY started_at,rowid"),
    Work => "SELECT * FROM btcc_guided_works WHERE work_id=?1",
    Plan => "SELECT * FROM btcc_guided_work_plan_revisions WHERE work_id=?1 ORDER BY revision DESC LIMIT 1",
    Checkpoints => "SELECT * FROM btcc_guided_work_checkpoint_revisions WHERE work_id=?1 ORDER BY revision",
    PlanCheckpoint => "SELECT * FROM btcc_guided_work_checkpoint_revisions WHERE work_id=?1 AND plan_revision_id=?2 ORDER BY revision DESC LIMIT 1",
    Disposition => "SELECT * FROM btcc_guided_work_disposition_revisions WHERE work_id=?1 ORDER BY revision DESC LIMIT 1",
    DelegatedCompletion => "SELECT 1 FROM btcc_subsession_delegations d INDEXED BY idx_btcc_graph_work JOIN btcc_steward_results x ON x.relation_id=d.relation_id JOIN btcc_guided_works child ON child.work_id=d.root_work_id JOIN btcc_turns t ON t.turn_id=x.child_turn_id WHERE json_extract(d.packet_json,'$.parent_work_ref.work_id')=?1 AND json_extract(d.packet_json,'$.parent_work_ref.plan_revision_id')=?2 AND json_extract(d.packet_json,'$.child_role')='steward' AND x.status='success' AND child.status='completed' AND t.semantic_state='delivered' AND NOT EXISTS (SELECT 1 FROM btcc_subsession_directions i WHERE i.relation_id=d.relation_id AND i.status='pending') LIMIT 1",
    Review => "SELECT * FROM btcc_guided_work_review_revisions WHERE work_id=?1 ORDER BY revision DESC LIMIT 1",
    DelegatedAny => "SELECT 1 FROM btcc_subsession_delegations d INDEXED BY idx_btcc_graph_work WHERE json_extract(d.packet_json,'$.parent_work_ref.work_id')=?1 AND json_extract(d.packet_json,'$.parent_work_ref.plan_revision_id')=?2 LIMIT 1",
    DelegatedDirectionPending => "SELECT 1 FROM btcc_subsession_delegations d INDEXED BY idx_btcc_graph_work JOIN btcc_subsession_directions i ON i.relation_id=d.relation_id WHERE json_extract(d.packet_json,'$.parent_work_ref.work_id')=?1 AND i.status='pending' LIMIT 1",
    DelegatedSummary => "SELECT x.summary,x.child_turn_id,x.child_session_id FROM btcc_subsession_delegations d INDEXED BY idx_btcc_graph_work JOIN btcc_steward_results x ON x.relation_id=d.relation_id WHERE json_extract(d.packet_json,'$.parent_work_ref.work_id')=?1 ORDER BY x.rowid DESC LIMIT 1",
    StewardParentWork => "SELECT json_extract(d.packet_json,'$.parent_work_ref.work_id') AS work_id FROM btcc_session_relations r JOIN btcc_subsession_delegations d ON d.relation_id=r.relation_id WHERE r.child_session_id=?1",
    TurnDelegationOpen => "SELECT 1 FROM btcc_session_relations r WHERE r.parent_session_id=?1 AND r.parent_turn_id=?2 AND r.activity_role IN ('steward','worker') AND (r.activity_terminal=0 OR EXISTS(SELECT 1 FROM btcc_subsession_directions i WHERE i.relation_id=r.relation_id AND i.status='pending') OR (SELECT t.semantic_state FROM btcc_turns t WHERE t.session_id=r.child_session_id ORDER BY t.rowid DESC LIMIT 1) IN ('admitted','delivery_committed')) LIMIT 1",
    WorkDelegationOpen => "SELECT 1 FROM btcc_subsession_delegations d INDEXED BY idx_btcc_graph_work JOIN btcc_session_relations r ON r.relation_id=d.relation_id WHERE json_extract(d.packet_json,'$.parent_work_ref.work_id')=?1 AND r.activity_role IN ('steward','worker') AND (r.activity_terminal=0 OR EXISTS(SELECT 1 FROM btcc_subsession_directions i WHERE i.relation_id=r.relation_id AND i.status='pending') OR (SELECT t.semantic_state FROM btcc_turns t WHERE t.session_id=r.child_session_id ORDER BY t.rowid DESC LIMIT 1) IN ('admitted','delivery_committed')) LIMIT 1",
    CloseoutReview => "SELECT verdict FROM btcc_guided_work_review_revisions WHERE work_id=?1 AND subject IN ('result','completion') ORDER BY revision DESC LIMIT 1",
    HasResult => "SELECT 1 FROM btcc_guided_work_results WHERE work_id=?1 LIMIT 1",
    QueueHeld => "SELECT 1 FROM canon_session_queue q WHERE q.session_id=?1 AND q.epic_id=?2 AND state IN ('running','held') AND hold_reason IS NOT NULL AND turn_ended_at IS NOT NULL AND NOT EXISTS(SELECT 1 FROM btcc_turns t INDEXED BY idx_btcc_worker_live_turns WHERE t.session_id=q.session_id AND t.turn_id=q.step_turn_id AND t.semantic_state IN ('admitted','delivery_committed')) AND (hold_reason<>'step_unfinished' OR decision IS NOT NULL OR EXISTS(SELECT 1 FROM canon_session_queue other INDEXED BY canon_queue_chain WHERE other.session_id=?1 AND other.epic_id<>?2 AND other.state='running' AND other.hold_reason IS NULL AND other.turn_ended_at IS NULL))",
    QueueAwaitingDelegation => "SELECT 1 FROM canon_session_queue WHERE session_id=?1 AND epic_id=?2 AND state='running' AND hold_reason IS NULL AND turn_ended_at IS NOT NULL AND started_at<=?3",
    QueueContinued => "SELECT 1 FROM canon_session_queue WHERE session_id=?1 AND epic_id=?2 AND state='done' AND decision='continue'",
    QueueItem => "SELECT state,hold_reason,COALESCE(result_reported_at,decided_at) AS finished_at FROM canon_session_queue WHERE session_id=?1 AND epic_id=?2 AND state<>'removed'",
    Turn => "SELECT semantic_state FROM btcc_turns WHERE turn_id=?1",
    OwnActive => "SELECT 1 FROM btcc_turns INDEXED BY idx_btcc_worker_live_turns WHERE session_id=?1 AND semantic_state IN ('admitted','delivery_committed') LIMIT 1",
    DelegatedActive => "SELECT 1 FROM btcc_subsession_delegations d INDEXED BY idx_btcc_graph_work JOIN btcc_session_relations r ON r.relation_id=d.relation_id JOIN btcc_turns t INDEXED BY idx_btcc_worker_live_turns ON t.session_id=r.child_session_id WHERE json_extract(d.packet_json,'$.parent_work_ref.work_id')=?1 AND json_extract(d.packet_json,'$.child_role')='steward' AND t.semantic_state IN ('admitted','delivery_committed') LIMIT 1",
}
