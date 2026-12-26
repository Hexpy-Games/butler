//! All new operational SQL is covered by query-plan pins.
macro_rules! statements {
    ($($name:ident = $sql:literal;)+) => {
        $(pub const $name: &str = $sql;)+
        pub const ALL: &[(&str,&str)] = &[$((stringify!($name),$name)),+];
    }
}
statements! {
OPEN_MCP_SPEC = "SELECT * FROM canon_proposals INDEXED BY canon_proposals_mcp_spec WHERE json_extract(changes_json,'$[0].id')=?1 AND source='mcp' AND state='open' ORDER BY created_at DESC,id DESC";
WAITING_MCP_SPEC = "SELECT * FROM canon_proposals INDEXED BY canon_proposals_mcp_spec WHERE json_extract(changes_json,'$[0].id')=?1 AND source='mcp' AND state='open' AND awaits_app=1 ORDER BY created_at DESC,id DESC";
OPEN_MCP_SPEC_COUNTS = "SELECT CASE json_extract(p.changes_json,'$[0].op')
    WHEN 'spec.create' THEN json_extract(p.changes_json,'$[0].id')
    WHEN 'spec.edit' THEN n.epic_id
    END AS target_epic_id, COUNT(*)
    FROM canon_proposals p INDEXED BY canon_proposals_mcp_project
    LEFT JOIN canon_spec_nodes n ON n.node_id=json_extract(p.changes_json,'$[0].id')
        AND json_extract(p.changes_json,'$[0].op')='spec.edit'
    WHERE p.project_id=?1 AND p.source='mcp' AND p.state='open' AND p.awaits_app=1
    GROUP BY target_epic_id HAVING target_epic_id IS NOT NULL";
SETTLE_MCP_SPEC = "SELECT id,project_id,changes_json FROM canon_proposals INDEXED BY canon_proposals_mcp_project WHERE source='mcp' AND state='open' AND awaits_app=0 ORDER BY project_id,created_at";
EPIC_CANON_SPEC_IDS = "SELECT node_id FROM canon_spec_nodes WHERE epic_id=?1 AND scope_kind='project' AND visibility='canon'";
PLAN_SCOPE = "SELECT project_id FROM canon_plans WHERE id=?1";
EPIC_SCOPE = "SELECT project_id FROM canon_epics WHERE id=?1";
EPIC_BY_NUMBER = "SELECT id FROM canon_epics WHERE project_id=?1 AND number=?2";
PLANS = "SELECT * FROM canon_plans WHERE project_id=?1 ORDER BY status DESC,due_on IS NULL,due_on,created_at,id";
BACKLOG_REVISION = "SELECT count AS revision FROM canon_counters WHERE scope_kind='project' AND scope_ref=?1 AND key='backlog_revision'";
BUMP_BACKLOG = "INSERT INTO canon_counters(scope_kind,scope_ref,key,count) VALUES('project',?1,'backlog_revision',1) ON CONFLICT(scope_kind,scope_ref,key) DO UPDATE SET count=count+1";
BUMP_PLAN = "UPDATE canon_plans SET revision=revision+1,updated_at=?2 WHERE id=?1";
SPEC_CRITERIA = "SELECT * FROM canon_spec_criteria WHERE node_id=?1 AND revision=?2 ORDER BY criterion_id";
TAG_SCOPE = "SELECT project_id FROM canon_tags WHERE id=?1";
TAGS = "SELECT * FROM canon_tags WHERE project_id=?1 ORDER BY name_key";
TAG = "SELECT * FROM canon_tags WHERE id=?1";
TAG_NAME = "SELECT * FROM canon_tags WHERE project_id=?1 AND name_key=?2";
INSERT_TAG = "INSERT INTO canon_tags(id,project_id,name,name_key,color,created_at,updated_at,created_by) VALUES(?1,?2,?3,?4,?5,?6,?6,?7)";
EDIT_TAG = "UPDATE canon_tags SET name=?2,name_key=?3,color=?4,revision=revision+1,updated_at=?5 WHERE id=?1 AND revision=?6";
DELETE_TAG = "DELETE FROM canon_tags WHERE id=?1";
EPIC_TAGS = "SELECT t.id,t.name,t.color FROM canon_epic_tags a JOIN canon_tags t ON t.id=a.tag_id WHERE a.epic_id=?1 ORDER BY t.name_key";
TAG_EPICS = "SELECT e.id,e.revision FROM canon_epic_tags a JOIN canon_epics e ON e.id=a.epic_id WHERE a.tag_id=?1 ORDER BY a.epic_id";
CLEAR_TAGS = "DELETE FROM canon_epic_tags WHERE epic_id=?1";
ASSIGN_TAG = "INSERT INTO canon_epic_tags(epic_id,tag_id) VALUES(?1,?2) ON CONFLICT DO NOTHING";
BUMP_EPIC = "UPDATE canon_epics SET revision=revision+1,updated_at=?2 WHERE id=?1 AND revision=?3";
PRIORITIES = "SELECT levels,revision FROM canon_priorities WHERE project_id=?1";
PUT_PRIORITIES = "INSERT INTO canon_priorities(project_id,levels,revision,updated_at,updated_by) VALUES(?1,?2,1,?3,?4) ON CONFLICT(project_id) DO UPDATE SET levels=excluded.levels,revision=revision+1,updated_at=excluded.updated_at,updated_by=excluded.updated_by";
PRIORITY_EPICS = "SELECT id,revision FROM canon_epics WHERE project_id=?1 AND priority=?2";
CLEAR_PRIORITY = "UPDATE canon_epics SET priority=NULL WHERE project_id=?1 AND priority=?2";
EPIC_GIT = "SELECT epic_id,kind,ref,title,tip,worked,pushed_tip,repo,linked_tip,linked_at FROM canon_epic_git WHERE epic_id=?1 ORDER BY kind,linked_at,ref";
PROJECT_GIT = "SELECT g.epic_id,g.kind,g.ref,g.title,g.tip,g.worked,g.pushed_tip,g.repo,g.linked_tip,g.linked_at FROM canon_epics e CROSS JOIN canon_epic_git g ON g.epic_id=e.id WHERE e.project_id=?1 ORDER BY coalesce(e.canon_status,'') IN ('done','cancelled'),g.epic_id,g.kind,g.linked_at,g.ref";
UNLINK_GIT = "DELETE FROM canon_epic_git WHERE epic_id=?1 AND kind=?2 AND (repo,ref) NOT IN (SELECT json_extract(value,'$[0]'),json_extract(value,'$[1]') FROM json_each(?3))";
LINK_GIT = "INSERT INTO canon_epic_git(epic_id,kind,repo,ref,title,linked_tip,tip,worked,pushed_tip,linked_at,linked_by) VALUES(?1,?2,?3,?4,?5,?6,?6,?7,?8,?9,?10)";
OBSERVE_GIT = "UPDATE canon_epic_git SET tip=?5,worked=max(worked,?6),pushed_tip=coalesce(?7,pushed_tip) WHERE epic_id=?1 AND kind=?2 AND repo=?3 AND ref=?4";
ATTACHED_GIT = "SELECT g.epic_id,g.kind,g.repo,g.ref FROM json_each(?1) ids JOIN canon_epic_git g ON g.epic_id=ids.value ORDER BY g.kind,g.linked_at,g.ref";
PUBLISHED = "UPDATE canon_events SET published=1 WHERE seq=?1 AND published=0";
}
