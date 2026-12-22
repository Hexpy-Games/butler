//! Apply sequential changes from one turn's rule snapshot in acceptance order.
use super::{forget, support};
use butler_e2e::e2e::{
    HarnessError,
    cassette::Cassette,
    scenario::{Fixture, Setup},
};
use serde_json::{Value, json};
use std::{fs, time::Duration};

const CORRECT: &str = "Correct my saved bike lock code to 6501, then correct it again to 6502.";
const FORGET: &str = "Correct my saved bike lock code to 6503, then forget the same rule.";
const SAVE: &str = "Remember this durable explicit rule: answer with metric units.";
const TEXT: &str = "Answer with metric units.";
const UPDATE: &str = "update_explicit_memory";

#[tokio::test]
async fn rules_same_turn_changes_apply_in_order() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    tokio::try_join!(
        sequence("RULES-SEQUENCE-HELD", true),
        sequence("RULES-SEQUENCE-FREE", false)
    )?;
    Ok(())
}

async fn sequence(name: &str, hold_lease: bool) -> Result<(), HarnessError> {
    let setup = Setup::new(name)?
        .fixture(Fixture::Empty)
        .stub_cassette(stub()?);
    let s = forget::start(setup).await?;
    let data = &s.sandbox.data;
    let root = data.join("cognition/memory/rules");
    let captures = root.join("captures");
    let saved = support::tool(&s, "general", forget::GLOBAL, UPDATE).await?;
    assert_eq!(saved["ok"], true, "{saved}");
    support::committed(data, &saved).await;
    s.provider()?
        .add_placeholder("TARGET", saved["rule"].as_str().unwrap());

    let lease = if hold_lease {
        let lock = rusqlite::Connection::open(
            data.join("cognition/consolidation/locks/consolidation.lock.coord.sqlite"),
        )?;
        lock.busy_timeout(Duration::from_secs(5))?;
        lock.execute_batch("BEGIN EXCLUSIVE")?;
        Some(lock)
    } else {
        None
    };
    assert_eq!(s.turn("general", CORRECT).await?.1["state"], "delivered");
    let requests = s.provider()?.requests();
    let first = support::model_output(&requests, Some("call_fix1")).unwrap();
    let second = support::model_output(&requests, Some("call_fix2")).unwrap();
    assert_eq!(first["ok"], true, "{first}");
    assert_eq!(second["ok"], true, "{second}");
    if hold_lease {
        // Earlier versions could leave this pair of accepted captures blocked in the queue.
        assert_eq!(first["output"]["state"], "pending");
        assert_eq!(second["output"]["state"], "pending");
        assert_eq!(fs::read_dir(&captures)?.count(), 2);
    }
    drop(lease);
    support::until(|| fs::read_dir(&captures).is_ok_and(|mut rows| rows.next().is_none())).await;
    let rows = support::active_rules(data);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["handle"], saved["rule"]);
    let record = rows[0]["record_id"].as_str().unwrap();
    assert_eq!(
        fs::read_to_string(root.join(format!("{record}.md")))?,
        "The user's bike lock code is 6502."
    );
    let binding = support::read_json(&root.join(format!("{record}.source.json"))).unwrap();
    let operations: Vec<_> = binding["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| &row["operation_id"])
        .collect();
    let expected =
        [&saved, &first["output"], &second["output"]].map(|output| &output["operation_id"]);
    assert_eq!(operations, expected);
    let section = support::active_section(&s, "general", forget::ASK).await?;
    assert!(section.contains("6502") && !section.contains("6501") && !section.contains("5400"));

    assert_eq!(s.turn("general", FORGET).await?.1["state"], "delivered");
    let requests = s.provider()?.requests();
    for id in ["call_fix3", "call_drop"] {
        let output = support::model_output(&requests, Some(id)).unwrap();
        assert_eq!(output["ok"], true, "{output}");
    }
    support::until(|| fs::read_dir(&captures).is_ok_and(|mut rows| rows.next().is_none())).await;
    assert_eq!(support::active_rules(data), [] as [Value; 0]);

    let saved = support::tool(&s, "general", SAVE, UPDATE).await?;
    assert_eq!(saved["ok"], true, "{saved}");
    support::committed(data, &saved).await;
    let rows = support::active_rules(data);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["handle"], saved["rule"]);
    let record = rows[0]["record_id"].as_str().unwrap();
    assert_eq!(fs::read_to_string(root.join(format!("{record}.md")))?, TEXT);
    s.finish().await
}

fn stub() -> Result<Cassette, HarnessError> {
    let mut cassette = Cassette::load("MEM-01")?;
    support::add_call(
        &mut cassette,
        forget::GLOBAL,
        UPDATE,
        &json!({"kind":"instruction","text":"The user's bike lock code is 5400.","source":forget::GLOBAL}),
    );
    support::add_call(
        &mut cassette,
        SAVE,
        UPDATE,
        &json!({"kind":"instruction","text":TEXT,"source":SAVE}),
    );
    let correction = |code, source| {
        json!({
            "kind":"instruction","text":format!("The user's bike lock code is {code}."),
            "source":source,"replaces":"{{TARGET}}"
        })
    };
    add_turn(
        &mut cassette,
        CORRECT,
        "ed",
        &[
            ("fix1", UPDATE, correction(6501, CORRECT)),
            ("fix2", UPDATE, correction(6502, CORRECT)),
        ],
    );
    add_turn(
        &mut cassette,
        FORGET,
        "rm",
        &[
            ("fix3", UPDATE, correction(6503, FORGET)),
            (
                "drop",
                "forget_explicit_memory",
                json!({"rule":"{{TARGET}}","source":FORGET}),
            ),
        ],
    );
    add_turn(&mut cassette, forget::ASK, "ask", &[]);
    support::historical(&mut cassette);
    Ok(cassette)
}

fn add_turn(cassette: &mut Cassette, user: &str, turn: &str, calls: &[(&str, &str, Value)]) {
    for round in 0..=calls.len() {
        let mut exchange = cassette.exchanges[usize::from(round != 0)].clone();
        exchange.request.key.user_request = user.into();
        exchange.request.key.round =
            vec![cassette.exchanges[1].request.key.round.clone(); round].concat();
        let item = if let Some((id, name, args)) = calls.get(round) {
            json!({"type":"function_call","id":format!("fc_{id}"),"call_id":format!("call_{id}"),
                "name":name,"status":"completed","arguments":args.to_string()})
        } else {
            json!({"type":"message","id":format!("msg_seq_{turn}"),"role":"assistant","status":"completed",
                "content":[{"type":"output_text","text":"Done.","annotations":[]}]})
        };
        exchange.response = support::response(&item);
        cassette.exchanges.push(exchange);
    }
}
