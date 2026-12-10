//! The parent's answer-blocks round over collected child images.
use serde_json::{Value, json};

/// A Markdown table naming the same rows as the answer's table block.
const REPEATED_TABLE: &str =
    "| Image | Count |\n|---|---:|\n| **First** | 1 |\n| [Second](https://example.com/) | 1 |";
/// A Markdown table of other rows, which no block shows.
pub(crate) const OTHER_TABLE: &str = "| Step | Result |\n|---|---|\n| Collect | Done |";

pub(super) fn parent_item(body: &Value, step: &mut usize) -> Value {
    let current = *step;
    *step += 1;
    // The parent cites the page only its steward read: delegated reads are
    // this conversation's provenance.
    let (name, args) = match current {
        0 => {
            let pattern = regex::Regex::new(r"img_[a-z0-9]{10,12}").unwrap();
            let mut ids = pattern
                .find_iter(&body.to_string())
                .map(|m| m.as_str().to_owned())
                .collect::<Vec<_>>();
            ids.sort();
            ids.dedup();
            assert_eq!(ids.len(), 2, "parent received two collected ids");
            (
                "answer_blocks",
                with_v2_children(
                    json!({"v":2,"blocks":[
                {"type":"cards","items":[
                    {"title":"First image","img":ids[0],"source":"https://example.com/","checked":chrono::Utc::now().with_timezone(&chrono::FixedOffset::east_opt(5 * 3600 + 45 * 60).unwrap()).to_rfc3339(),"value":{"amount":2,"unit":"items"}},
                    {"title":"Second image","img":ids[1]}]},
                {"type":"gallery","items":[{"img":ids[0],"caption":"First image"},{"img":ids[1],"caption":"Second image"}]},
                {"type":"table","columns":["Image","Count"],"rows":[["First",1],["Second",1]]}]}),
                    &ids[0],
                ),
            )
        }
        _ => {
            // The prose repeats the table block row for row; the reply keeps
            // the block and drops the repeated Markdown table.
            return json!({"type":"message","id":"answer","role":"assistant","status":"completed","content":[{"type":"output_text","text":format!("Two images compared.\n\n{REPEATED_TABLE}\n\n{OTHER_TABLE}\n\nBoth were checked."),"annotations":[]}]});
        }
    };
    json!({"type":"function_call","id":format!("parent-{current}"),"call_id":format!("parent-{current}"),"name":name,"arguments":args.to_string(),"status":"completed"})
}

pub(crate) fn with_v2_children(mut spec: Value, image: &str) -> Value {
    let fixture: Value =
        serde_json::from_str(include_str!("../../answer_blocks/fixtures.json")).unwrap();
    let mut blocks = fixture["specs"]["v2"]["blocks"].as_array().unwrap().clone();
    blocks[1]["tabs"][1]["blocks"][0]["img"] = json!(image);
    spec["blocks"].as_array_mut().unwrap().extend(blocks);
    spec
}
