use super::*;
use butler_gateway::gateway::AppCanonOperation;
use rusqlite::OptionalExtension;

pub(super) async fn execute(
    storage: BtccStorage,
    ledger: progress::ProjectReader,
    op: AppCanonOperation,
    ctx: store::Context,
) -> Result<Value, GatewayApplicationError> {
    let result = match op {
        AppCanonOperation::BoundSessions => storage
            .canon_read(store::queue::bound_sessions)
            .await
            .map_err(error)?,
        AppCanonOperation::Queue { action, .. } if action == "cancellations" => {
            return storage
                .canon_read(store::queue::cancellations)
                .await
                .map_err(error);
        }
        AppCanonOperation::Queue { action, .. } if action == "running" => {
            return storage
                .canon_read(store::queue::running)
                .await
                .map_err(error);
        }
        AppCanonOperation::Queue { action, input, .. } if action == "owner" => {
            return storage
                .canon_read(move |db| {
                    store::queue::owner(
                        db,
                        input["epic_id"]
                            .as_str()
                            .ok_or(store::Error::Invalid("epic_id"))?,
                    )
                })
                .await
                .map_err(error);
        }
        AppCanonOperation::Queue { action, input, .. } if action == "step" => {
            return storage
                .canon_read(move |db| store::queue::step(db, field(&input, "op_id")?))
                .await
                .map_err(error);
        }
        AppCanonOperation::Queue {
            session_id,
            action,
            input: _,
        } if action == "get" => storage
            .canon_read(move |db| {
                store::queue::view(db, &session_id, &store::runtime::ProjectViews::new())
            })
            .await
            .map_err(error)?,
        AppCanonOperation::Queue {
            session_id,
            action,
            input,
        } if action == "edit" => edit(&storage, ctx, session_id, input).await?,
        // It drops the chat's drafts: their text must not stay in free pages.
        operation @ AppCanonOperation::SessionDeleted { .. } => storage
            .canon_erase(move |tx| write(tx, &ctx, operation))
            .await
            .map_err(error)?,
        operation => storage
            .canon_write(move |tx| write(tx, &ctx, operation))
            .await
            .map_err(error)?,
    };
    progress::enrich(&storage, &ledger, result).await
}

fn write(
    tx: &store::Transaction<'_>,
    ctx: &store::Context,
    operation: AppCanonOperation,
) -> store::Result<Value> {
    match operation {
        AppCanonOperation::Queue {
            session_id,
            action,
            input,
        } => match action.as_str() {
            "request" => store::queue::request(tx, ctx, &session_id, &input),
            "stop_running" => store::queue::engine::stop_running(tx, ctx, &session_id),
            "admit" => store::queue::engine::admit(
                tx,
                ctx,
                field(&input, "op_id")?,
                field(&input, "turn_id")?,
            ),
            "unadmit" => store::queue::engine::unadmit(
                tx,
                field(&input, "op_id")?,
                input["turn_id"].as_str(),
            ),
            "hold" => store::queue::decide_hold(
                tx,
                ctx,
                &session_id,
                field(&input, "epic_id")?,
                field(&input, "decision")?,
            ),
            "take" => {
                if let (Some(op), Some(turn)) = (
                    input["source_step_op_id"].as_str(),
                    input["source_turn_id"].as_str(),
                ) {
                    take_source(tx, op, turn)?;
                }
                store::queue::take_here(
                    tx,
                    ctx,
                    &session_id,
                    field(&input, "epic_id")?,
                    field(&input, "source_session_id")?,
                    input["source_step_op_id"].as_str(),
                )
            }
            _ => Err(store::Error::Invalid("queue operation")),
        },
        AppCanonOperation::StepTurnEnded {
            op_id,
            outcome,
            turn_id,
        } => store::queue::engine::turn_ended(tx, ctx, &op_id, &outcome, turn_id.as_deref()),
        AppCanonOperation::SessionDeleted {
            session_hint,
            op_id,
        } => store::queue::session_deleted(tx, ctx, &session_hint, &op_id),
        _ => Err(store::Error::Invalid("queue operation")),
    }
}

/// A step whose reply is committed is finished: refuse the move. Otherwise stop its turn in this same
/// transaction, so the source can never commit after the move.
fn take_source(tx: &store::Transaction<'_>, op: &str, turn: &str) -> store::Result<()> {
    let state: Option<String> = tx
        .query_row(
            "SELECT semantic_state FROM btcc_turns WHERE turn_id=?1",
            [turn],
            |r| r.get(0),
        )
        .optional()?;
    let held: bool = tx
        .query_row(
            "SELECT hold_reason IS NOT NULL FROM canon_session_queue WHERE step_op_id=?1",
            [op],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(false);
    match state.as_deref() {
        Some("delivery_committed") => Err(store::Error::Running),
        Some("delivered") if !held => Err(store::Error::Running),
        None | Some("admitted") => butler_turn::btcc::stop_within(tx, turn)
            .map(drop)
            .map_err(|error| store::Error::BodyCodec(std::io::Error::other(error))),
        _ => Ok(()),
    }
}

fn field<'a>(input: &'a Value, name: &str) -> store::Result<&'a str> {
    input[name]
        .as_str()
        .ok_or(store::Error::Invalid("missing queue field"))
}

async fn edit(
    storage: &BtccStorage,
    ctx: store::Context,
    session: String,
    input: Value,
) -> Result<Value, GatewayApplicationError> {
    storage
        .canon_write(move |tx| store::queue::edit(tx, &ctx, &session, &input))
        .await
        .map_err(error)
}
