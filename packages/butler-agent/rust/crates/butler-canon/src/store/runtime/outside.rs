/// Whether the turn `alias` had content from outside Butler, as SQL.
pub fn outside_turn_sql(alias: &str) -> String {
    format!(
        "(COALESCE(json_extract({alias}.context_json,'$.messageOrigin'),'') IN ('connector','outside_step') \
         OR COALESCE(json_extract({alias}.context_json,'$.scheduleRun.connector_event'),0)=1 \
         OR COALESCE(json_extract({alias}.context_json,'$.openedOutside'),0)=1)"
    )
}

/// The `below(id)` table: `session` (an SQL expression) and every session delegated below it.
pub fn below_sql(session: &str) -> String {
    format!(
        "WITH RECURSIVE below(id) AS (SELECT {session} UNION SELECT r.child_session_id FROM below JOIN btcc_session_relations r ON r.parent_session_id=below.id)"
    )
}

/// Whether a turn of the child session or one delegated below it has the given context note.
pub fn opened_below_sql(session: &str, note: &str) -> String {
    format!(
        "EXISTS({}
         SELECT 1 FROM below JOIN btcc_turns o ON o.session_id=below.id
         WHERE COALESCE(json_extract(o.context_json,'$.{note}'),0)=1)",
        below_sql(session)
    )
}

/// Whether the turn's stored text carries either outside mark.
pub fn outside_text_sql(alias: &str) -> String {
    let outside = outside_turn_sql(alias);
    format!("({outside} OR COALESCE(json_extract({alias}.context_json,'$.readOutside'),0)=1)")
}

/// Whether the child session or any descendant holds marked text.
pub fn outside_text_below_sql(session: &str) -> String {
    let outside = outside_text_sql("o");
    format!(
        "EXISTS(WITH RECURSIVE below(id) AS (
           SELECT {session}
           UNION
           SELECT r.child_session_id FROM below
           JOIN btcc_session_relations r ON r.parent_session_id=below.id
         )
         SELECT 1 FROM below JOIN btcc_turns o ON o.session_id=below.id
         WHERE {outside})"
    )
}

/// Whether the writer's text is marked and the reader's turn is clear.
pub fn outside_text_test_sql(writer: &str, reader: &str) -> String {
    let reader = outside_text_sql(reader);
    format!("({writer} AND NOT {reader})")
}
