use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct IndexRow {
    #[serde(rename = "type", deserialize_with = "tolerant")]
    pub(super) kind: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) uuid: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) parent_uuid: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) logical_parent_uuid: Option<String>,
    #[serde(deserialize_with = "flag")]
    pub(super) is_sidechain: bool,
    #[serde(deserialize_with = "tolerant")]
    pub(super) cwd: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) custom_title: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) ai_title: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct DescribeRow {
    #[serde(rename = "type", deserialize_with = "tolerant")]
    pub(super) kind: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) cwd: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) timestamp: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) entrypoint: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) custom_title: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) ai_title: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "mirrors the independent flags of a session file row"
)]
pub(super) struct Row<'a> {
    #[serde(rename = "type", deserialize_with = "tolerant")]
    pub(super) kind: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) timestamp: Option<String>,
    #[serde(deserialize_with = "flag")]
    pub(super) is_sidechain: bool,
    #[serde(deserialize_with = "flag")]
    pub(super) is_meta: bool,
    #[serde(deserialize_with = "flag")]
    pub(super) is_visible_in_transcript_only: bool,
    #[serde(deserialize_with = "flag")]
    pub(super) is_compact_summary: bool,
    #[serde(deserialize_with = "flag")]
    pub(super) from_connector: bool,
    #[serde(deserialize_with = "tolerant")]
    pub(super) prompt_source: Option<String>,
    #[serde(deserialize_with = "origin")]
    pub(super) origin: Origin,
    #[serde(deserialize_with = "flag")]
    pub(super) host_says_not_typed: bool,
    #[serde(deserialize_with = "flag")]
    pub(super) text_not_typed: bool,
    #[serde(borrow)]
    pub(super) message: Option<&'a RawValue>,
}

#[derive(Default, PartialEq, Eq)]
pub(super) enum Origin {
    #[default]
    Absent,
    Human,
    Peer,
    Other,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Message<'a> {
    #[serde(borrow)]
    content: Option<&'a RawValue>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) model: Option<String>,
}

impl<'a> Message<'a> {
    pub(super) fn blocks(&self) -> impl Iterator<Item = Block> + 'a {
        let content = self.content.map(RawValue::get).unwrap_or_default();
        let text = content.starts_with('"').then(|| Block {
            kind: Some("text".to_owned()),
            text: serde_json::from_str(content).ok(),
            name: None,
        });
        let blocks: Vec<&RawValue> = if content.starts_with('[') {
            serde_json::from_str(content).unwrap_or_default()
        } else {
            Vec::new()
        };
        text.into_iter().chain(
            blocks
                .into_iter()
                .filter_map(|block| object(block.get().as_bytes())),
        )
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub(super) struct Block {
    #[serde(rename = "type", deserialize_with = "tolerant")]
    pub(super) kind: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) text: Option<String>,
    #[serde(deserialize_with = "tolerant")]
    pub(super) name: Option<String>,
}

pub(super) fn object<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Option<T> {
    let first = bytes.iter().find(|byte| !byte.is_ascii_whitespace());
    if first != Some(&b'{') {
        return None;
    }
    serde_json::from_slice(bytes).ok()
}

pub(super) fn is_conversation(kind: Option<&str>) -> bool {
    matches!(kind, Some("user" | "assistant"))
}

fn tolerant<'de, D: Deserializer<'de>, T: Deserialize<'de>>(de: D) -> Result<Option<T>, D::Error> {
    let raw = <&RawValue>::deserialize(de)?;
    Ok(serde_json::from_str(raw.get()).ok())
}

fn flag<'de, D: Deserializer<'de>>(de: D) -> Result<bool, D::Error> {
    let raw = <&RawValue>::deserialize(de)?;
    Ok(!matches!(raw.get(), "false" | "null"))
}

fn origin<'de, D: Deserializer<'de>>(de: D) -> Result<Origin, D::Error> {
    #[derive(Deserialize)]
    struct Kind {
        #[serde(default, deserialize_with = "tolerant")]
        kind: Option<String>,
    }

    let raw = <&RawValue>::deserialize(de)?;
    let kind = object::<Kind>(raw.get().as_bytes()).and_then(|origin| origin.kind);
    Ok(match kind.as_deref() {
        Some("human") => Origin::Human,
        Some("peer") => Origin::Peer,
        _ => Origin::Other,
    })
}
