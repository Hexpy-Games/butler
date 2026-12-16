//! Reply text written beside answer_blocks and a wait:false card is the start
//! of the answer: the card opens beside a complete reply and nothing waits.
use super::common::run;
use butler_e2e::e2e::{HarnessError, gateway::turn_state};
use serde_json::json;

#[tokio::test]
async fn reply_text_beside_an_open_card_is_delivered() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let lead = "Both bags fit; B is the deeper one.";
    let rest = "B still passes because the depth limit is 23 cm.";
    let spec = json!({"v":1,"blocks":[{"type":"table","id":"cmp","columns":["Bag","Depth"],
        "rows":[["A","20 cm"],["B","22 cm"]]}]});
    let card = json!({"wait":false,"questions":[{"id":"next","eyebrow":"Bags","title":"Which bag should I book?",
        "kind":"single","allow_custom":false,
        "options":[{"id":"a","label":"Bag A"},{"id":"b","label":"Bag B"}]}]});
    let r = run(
        "REPLY-BESIDE-CARD",
        vec![
            json!({"role":"assistant","content":lead,"tool_calls":[
                {"id":"blocks_1","type":"function","function":{"name":"answer_blocks","arguments":spec.to_string()}},
                {"id":"card_1","type":"function","function":{"name":"ask_user","arguments":card.to_string()}}]}),
            json!({"role":"assistant","content":rest}),
        ],
        "Do bags A and B fit the cabin depth limit? Compare them in a table.",
    )
    .await?;
    let reply = r.reply.unwrap_or_default();
    assert_eq!(turn_state(&r.turn), "delivered", "{}", r.turn);
    assert_eq!(reply["answer_blocks"].as_array().map_or(0, Vec::len), 1);
    assert_eq!(reply["text"], format!("{lead}\n\n{rest}"), "{reply}");
    assert_eq!(r.pending_questions.as_array().map_or(0, Vec::len), 1);
    Ok(())
}
