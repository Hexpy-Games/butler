//! Canon online statements; every one in `ALL` is covered by the query-plan pin.
//! WIPE_WORK_INTENTS takes one 과제 id (run per 과제 so it seeks canon_intents_work; the IN-subquery form
//! scans canon_intents). The other WIPE_* take the project id.
macro_rules! statements {
    ($($name:ident = $sql:literal;)+) => {
        $(pub const $name: &str = $sql;)+
        pub const ALL: &[(&str,&str)] = &[$((stringify!($name),$name)),+];
    }
}
statements! {
LINK = "SELECT * FROM canon_space_links WHERE project_id=?1";
LINK_BY_SPACE = "SELECT * FROM canon_space_links WHERE space_id=?1";
INSERT_LINK = "INSERT INTO canon_space_links(project_id,space_id,account_id,role,state,linked_at) VALUES(?1,?2,?3,?4,'linked',?5)";
SET_STATE = "UPDATE canon_space_links SET state=?2 WHERE space_id=?1";
SET_ROLE = "UPDATE canon_space_links SET role=?2 WHERE space_id=?1";
DELETE_LINK = "DELETE FROM canon_space_links WHERE project_id=?1";
PROJECT_USED = "SELECT EXISTS(SELECT 1 FROM canon_plans WHERE project_id=?1) OR EXISTS(SELECT 1 FROM canon_epics WHERE project_id=?1) OR EXISTS(SELECT 1 FROM canon_tags WHERE project_id=?1) AS used";
PLAN_ROWS = "SELECT id,rowid FROM canon_plans WHERE project_id=?1";
EPIC_ROWS = "SELECT id,rowid FROM canon_epics WHERE project_id=?1";
TAG_ROWS = "SELECT id,rowid FROM canon_tags WHERE project_id=?1";
EPIC_IN_PROJECT = "SELECT 1 AS found FROM canon_epics WHERE id=?1 AND project_id=?2";
PLAN_OWNER = "SELECT project_id FROM canon_plans WHERE id=?1";
EPIC_OWNER = "SELECT project_id FROM canon_epics WHERE id=?1";
TAG_OWNER = "SELECT project_id FROM canon_tags WHERE id=?1";
PUT_PLAN = "INSERT INTO canon_plans(id,project_id,title,created_at,updated_at,created_by) VALUES(?1,?2,'',0,0,'{}') ON CONFLICT(id) DO NOTHING";
PUT_EPIC = "INSERT INTO canon_epics(id,project_id,title,origin,created_at,updated_at,created_by) VALUES(?1,?2,'','board',0,0,'{}') ON CONFLICT(id) DO NOTHING";
PUT_TAG = "INSERT INTO canon_tags(id,project_id,name,name_key,color,created_at,updated_at,created_by) VALUES(?1,?2,'#',?1,'gray',0,0,'{}') ON CONFLICT(id) DO NOTHING";
DELETE_EPIC = "DELETE FROM canon_epics WHERE id=?1 AND project_id=?2";
DELETE_TAG = "DELETE FROM canon_tags WHERE id=?1 AND project_id=?2";
WIPE_SESSIONS = "SELECT session_id FROM canon_session_queue WHERE epic_id IN (SELECT id FROM canon_epics WHERE project_id=?1) UNION SELECT session_id FROM canon_session_queue WHERE held_by_epic_id IN (SELECT id FROM canon_epics WHERE project_id=?1)";
WIPE_WORK_INTENTS = "DELETE FROM canon_intents WHERE json_extract(payload_json,'$.work_id')=?1";
WIPE_RUNNING = "INSERT INTO canon_step_cancellations(op_id,epic_id,source_session_id) SELECT q.step_op_id,q.epic_id,q.session_id FROM canon_epics e CROSS JOIN canon_session_queue q INDEXED BY canon_queue_epic WHERE e.project_id=?1 AND q.epic_id=e.id AND q.state='running' AND q.step_op_id IS NOT NULL ON CONFLICT(op_id) DO NOTHING";
FORGET_RUNNING = "INSERT INTO canon_step_cancellations(op_id,epic_id,source_session_id) SELECT q.step_op_id,q.epic_id,q.session_id FROM canon_session_queue q INDEXED BY canon_queue_epic WHERE q.epic_id=?1 AND q.state='running' AND q.step_op_id IS NOT NULL ON CONFLICT(op_id) DO NOTHING";
WIPE_HOLDS = "UPDATE canon_session_queue SET state=CASE WHEN state='held' THEN 'waiting' ELSE state END,hold_reason=NULL,held_by_epic_id=NULL WHERE held_by_epic_id IN (SELECT id FROM canon_epics WHERE project_id=?1)";
WIPE_QUEUE = "DELETE FROM canon_session_queue WHERE epic_id IN (SELECT id FROM canon_epics WHERE project_id=?1)";
WIPE_WORK_LINKS = "DELETE FROM canon_epic_work_links WHERE epic_id IN (SELECT id FROM canon_epics WHERE project_id=?1)";
WIPE_SESSION_LINKS = "DELETE FROM canon_session_epics WHERE epic_id IN (SELECT id FROM canon_epics WHERE project_id=?1)";
WIPE_SPEC_BINDINGS = "UPDATE canon_spec_nodes SET epic_id=NULL,revision=revision+1,updated_at=?2 WHERE epic_id IN (SELECT id FROM canon_epics WHERE project_id=?1)";
WIPE_EMPTY_CHAINS = "DELETE FROM canon_session_queue_chains WHERE session_id=?1 AND NOT EXISTS(SELECT 1 FROM canon_session_queue q WHERE q.session_id=?1 AND q.chain_id=canon_session_queue_chains.chain_id)";
QUEUE_HEAD = "INSERT INTO canon_session_queue_heads(session_id,graph_revision) VALUES(?1,1) ON CONFLICT(session_id) DO UPDATE SET graph_revision=graph_revision+1 RETURNING graph_revision";
DELETE_PROJECT_EPICS = "DELETE FROM canon_epics WHERE project_id=?1";
DELETE_PROJECT_TAGS = "DELETE FROM canon_tags WHERE project_id=?1";
RETAIN_EPIC_ROWS = "SELECT * FROM canon_epics WHERE project_id=?1";
RETAIN_PLAN_ROWS = "SELECT * FROM canon_plans WHERE project_id=?1";
RETAIN_TAG_ROWS = "SELECT * FROM canon_tags WHERE project_id=?1";
RETAIN_SESSION_LINKS = "SELECT s.* FROM canon_epics e JOIN canon_session_epics s ON s.epic_id=e.id WHERE e.project_id=?1";
RETAIN_SPEC_BINDINGS = "SELECT n.* FROM canon_epics e JOIN canon_spec_nodes n ON n.epic_id=e.id WHERE e.project_id=?1";
RETAIN_EPIC_SPEC_NODES = "SELECT node_id FROM canon_spec_nodes WHERE epic_id=?1";
RETAIN_INSERT = "INSERT INTO canon_retained(project_id,kind,id,row,retained_at,import_id) VALUES(?1,?2,?3,?4,?5,?6)";
}
/// Whole link table for the status view and the supervisor: one row per linked project.
pub const LINKS: &str = "SELECT * FROM canon_space_links ORDER BY linked_at";
/// The newest rowid per placeholder table (min/max optimisation, one index step each); not pinned.
pub const MARKS: &str = "SELECT COALESCE((SELECT MAX(rowid) FROM canon_plans),0) AS plans,COALESCE((SELECT MAX(rowid) FROM canon_epics),0) AS epics,COALESCE((SELECT MAX(rowid) FROM canon_tags),0) AS tags";
/// Plan deletes check `canon_session_queue_chains.plan_id` (ON DELETE SET NULL, no index), so they are not pinned.
pub const DELETE_PLAN: &str = "DELETE FROM canon_plans WHERE id=?1 AND project_id=?2";
pub const DELETE_PROJECT_PLANS: &str = "DELETE FROM canon_plans WHERE project_id=?1";
