//! Effects, Work and the delegation text below the deleted sessions.
use rusqlite::{Connection, OptionalExtension, params};

use super::{PAGE, SqlitePurgeRepository, StorageError, StorageResult, json, rows, texts};

/// Effects go before the Work that names them, hints and payloads before effects.
pub(super) async fn delete_effects(
    purge: &SqlitePurgeRepository,
    sessions: &str,
    turn_chunks: &[String],
) -> StorageResult<()> {
    for turns in turn_chunks {
        delete_effects_of(
            purge,
            "SELECT 'operation-turn:'||value FROM json_each(?1)".to_owned(),
            turns,
        )
        .await?;
    }
    delete_effects_of(purge, rows::UNSHARED_WORKS.to_owned(), sessions).await
}

async fn delete_effects_of(
    purge: &SqlitePurgeRepository,
    works: String,
    ids: &str,
) -> StorageResult<()> {
    loop {
        let (works, ids) = (works.clone(), ids.to_owned());
        let changed = purge
            .transaction(move |tx| {
                let effects = texts(
                    tx,
                    &format!(
                        "SELECT effect_id FROM btcc_guided_effects \
                         WHERE work_id IN ({works}) LIMIT {PAGE}"
                    ),
                    &[&ids],
                )?;
                let page = json(&effects)?;
                for table in [
                    "btcc_guided_effect_recovery_hints",
                    "btcc_guided_effect_recovery_payloads",
                    "btcc_guided_effects",
                ] {
                    tx.execute(
                        &format!(
                            "DELETE FROM {table} \
                             WHERE effect_id IN (SELECT value FROM json_each(?1))"
                        ),
                        [&page],
                    )
                    .map_err(StorageError::sqlite)?;
                }
                Ok(effects.len())
            })
            .await?;
        if changed == 0 {
            return Ok(());
        }
    }
}

/// Records of unshared Work, children before the Work row. Canon-linked Work
/// keeps its row, plan, progress, review, disposition and results.
pub(super) async fn delete_works(
    purge: &SqlitePurgeRepository,
    sessions: &str,
) -> StorageResult<()> {
    let erased = purge.storage.execute(|db| rows::erased_works(db)).await?;
    let tasks = format!(
        "SELECT task_id FROM btcc_work_tasks WHERE work_id IN ({})",
        rows::UNSHARED_WORKS
    );
    let waits = format!(
        "DELETE FROM btcc_work_task_waits WHERE rowid IN (\
         SELECT rowid FROM btcc_work_task_waits \
         WHERE task_id IN ({tasks}) OR after_task_id IN ({tasks}) LIMIT {PAGE})"
    );
    purge.delete_all(waits, vec![sessions.to_owned()]).await?;
    let unshared = [
        "btcc_work_tasks",
        "btcc_guided_work_mutations",
        "btcc_guided_work_relation_commands",
        "btcc_guided_work_disposition_commands",
        "btcc_guided_work_legacy_imports",
        "btcc_guided_work_effect_blockers",
    ];
    let whole = [
        "btcc_guided_work_results",
        "btcc_guided_work_review_revisions",
        "btcc_guided_work_checkpoint_revisions",
        "btcc_guided_work_plan_revisions",
        "btcc_guided_work_disposition_revisions",
        "btcc_guided_works",
    ];
    let tables = unshared
        .map(|table| (table, rows::UNSHARED_WORKS.to_owned()))
        .into_iter()
        .chain(whole.map(|table| (table, erased.clone())));
    for (table, works) in tables {
        let sql = format!(
            "DELETE FROM {table} WHERE rowid IN (SELECT rowid FROM {table} \
             WHERE work_id IN ({works}) LIMIT {PAGE})"
        );
        purge.delete_all(sql, vec![sessions.to_owned()]).await?;
    }
    Ok(())
}

/// What parents and children told each other. The relation row stays, without
/// its title; a delegation of shared Work is left as it is.
pub(super) async fn delete_delegated_text(
    purge: &SqlitePurgeRepository,
    sessions: &str,
) -> StorageResult<()> {
    let mut after = String::new();
    loop {
        let (ids, cursor) = (sessions.to_owned(), after.clone());
        let relations = purge
            .storage
            .execute(move |db| {
                texts(
                    db,
                    &format!(
                        "SELECT relation_id FROM btcc_session_relations \
                         WHERE parent_session_id IN (SELECT value FROM json_each(?1)) \
                         AND relation_id>?2 ORDER BY relation_id LIMIT {PAGE}"
                    ),
                    &[&ids, &cursor],
                )
            })
            .await?;
        let Some(last) = relations.last() else {
            return Ok(());
        };
        after.clone_from(last);
        for relation in relations {
            loop {
                let (ids, relation) = (sessions.to_owned(), relation.clone());
                let changed = purge
                    .transaction(move |tx| empty_relation(tx, &ids, &relation))
                    .await?;
                if changed == 0 {
                    break;
                }
            }
        }
    }
}

fn empty_relation(db: &Connection, sessions: &str, relation: &str) -> StorageResult<usize> {
    let shared: bool = db
        .query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM btcc_subsession_delegations d \
                 WHERE d.relation_id=?2 AND d.root_work_id IN ({}))",
                rows::SHARED_WORKS
            ),
            [sessions, relation],
            |row| row.get(0),
        )
        .map_err(StorageError::sqlite)?;
    if shared {
        return Ok(0);
    }
    // Triggers clear the activity identity with the delegation, and a cleared
    // identity makes a later start derive it again. Put it back.
    let activity: Option<(Option<String>, Option<String>)> = db
        .query_row(
            "SELECT activity_role,activity_worker_id FROM btcc_session_relations \
             WHERE relation_id=?1",
            [relation],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(StorageError::sqlite)?;
    let Some((role, worker)) = activity else {
        return Ok(0);
    };
    let mut changed = 0;
    for table in [
        "btcc_subsession_directions",
        "btcc_subsession_outbox",
        "btcc_steward_results",
        "btcc_subsession_delegations",
    ] {
        changed += db
            .execute(
                &format!(
                    "DELETE FROM {table} WHERE rowid IN (SELECT rowid FROM {table} \
                     WHERE relation_id=?1 LIMIT {PAGE})"
                ),
                [relation],
            )
            .map_err(StorageError::sqlite)?;
    }
    db.execute(
        "UPDATE btcc_session_relations \
         SET safe_title='',activity_terminal=1,activity_role=?2,activity_worker_id=?3 \
         WHERE relation_id=?1",
        params![relation, role, worker],
    )
    .map_err(StorageError::sqlite)?;
    Ok(changed)
}
