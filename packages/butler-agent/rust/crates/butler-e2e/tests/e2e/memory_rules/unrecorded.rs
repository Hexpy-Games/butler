use super::{forget, sequence, support};
use butler_e2e::e2e::{
    HarnessError,
    scenario::{Fixture, Setup},
};
use serde_json::{Value, json};
use std::fs;

const TWICE: &str = "Forget this saved bike lock rule. Try again if it fails.";

#[tokio::test]
async fn rules_unrecorded_deletion_is_not_reported_as_pending() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut cassette = forget::stub()?;
    let args = json!({"rule":"{{TARGET}}","source":TWICE});
    sequence::add_turn(
        &mut cassette,
        TWICE,
        "twice",
        &[
            ("drop1", "forget_explicit_memory", args.clone()),
            ("drop2", "forget_explicit_memory", args),
        ],
    );
    support::historical(&mut cassette);
    let setup = Setup::new("RULES-UNRECORDED")?
        .fixture(Fixture::Empty)
        .stub_cassette(cassette);
    let s = forget::start(setup).await?;
    let data = &s.sandbox.data;
    let root = data.join("cognition/memory/rules");
    let index = root.join("INDEX.md");
    let backup = root.join("index-before-failure");
    let pending = root.join("pending.json");

    let output = support::tool(&s, "general", forget::GLOBAL, "update_explicit_memory").await?;
    assert_eq!(output["ok"], true, "{output}");
    support::committed(data, &output).await;
    let original = support::active_rules(data).pop().unwrap();
    s.provider()?
        .add_placeholder("TARGET", original["handle"].as_str().unwrap());

    fs::rename(&index, &backup)?;
    fs::create_dir(&index)?;
    let output = support::tool(&s, "general", forget::CORRECT, "update_explicit_memory").await?;
    assert_eq!(output["ok"], true, "{output}");
    support::until(|| pending.exists()).await;

    let output = support::tool(&s, "general", forget::FORGET, "forget_explicit_memory").await?;
    assert_eq!(output["ok"], false, "{output}");
    assert_eq!(
        output["error"]["message"],
        "The rule was not deleted. An earlier rule change has not finished.",
        "{output}"
    );
    assert_eq!(
        support::read_json(&pending).unwrap()["entry"]["state"],
        "active"
    );

    fs::remove_dir(&index)?;
    fs::rename(&backup, &index)?;
    support::until(|| !pending.exists()).await;
    let rules = support::active_rules(data);
    assert_eq!(rules.len(), 1);
    let record = rules[0]["record_id"].as_str().unwrap();
    assert_eq!(
        fs::read_to_string(root.join(format!("{record}.md")))?,
        "The user's bike lock code is 6401."
    );

    fs::rename(&index, &backup)?;
    fs::create_dir(&index)?;
    let chat = support::new_chat(&s, "Delete corrected rule").await?;
    let (_, turn) = s.turn(&chat, TWICE).await?;
    assert_eq!(turn["state"], "delivered");
    for call in ["call_drop1", "call_drop2"] {
        let output = support::model_output(&s.provider()?.requests(), Some(call)).unwrap();
        assert_eq!(output["ok"], false, "{output}");
        assert_eq!(
            output["error"]["message"], "Rule change is pending recovery.",
            "{output}"
        );
    }
    assert_eq!(
        support::read_json(&pending).unwrap()["entry"]["state"],
        "forgotten"
    );

    fs::remove_dir(&index)?;
    fs::rename(&backup, &index)?;
    support::until(|| !pending.exists()).await;
    assert_eq!(support::active_rules(data), [] as [Value; 0]);
    s.finish().await
}
