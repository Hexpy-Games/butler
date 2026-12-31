use std::collections::{BTreeSet, HashMap};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::ops::ControlFlow;

use butler_core::json::Utf16Prefix;

use super::describe::Metadata;
use super::rows::{IndexRow, Message, Row, is_conversation, object};
use super::user_text::visible_user_text;

const MAX_ROW_BYTES: u64 = 64 * 1024 * 1024;

/// One conversation turn on the selected session path.
pub struct Turn {
    /// Visible user text.
    pub user: String,
    /// Visible assistant text and any model and tool footer.
    pub assistant: String,
    /// Timestamp of the first kept row of the turn.
    pub started_at: String,
    /// Timestamp of the last kept row of the turn.
    pub completed_at: String,
}

/// Metadata and the number of turns emitted from a session.
pub struct Record {
    /// Custom title, AI title, or first line of visible user text.
    pub title: Option<String>,
    /// First working directory seen.
    pub cwd: Option<String>,
    /// Most recent compact summary encountered on the path read.
    pub summary: Option<String>,
    /// Number of turns delivered to the callback.
    pub turns: usize,
}

/// Indexes the session and emits turns on its selected path in file order.
/// A callback that breaks receives the last turn emitted.
///
/// # Errors
///
/// Returns an error if the stream cannot be read or positioned.
pub fn read<R: Read + Seek>(
    mut source: R,
    len: u64,
    emit: &mut dyn FnMut(Turn) -> ControlFlow<()>,
) -> io::Result<Record> {
    source.seek(SeekFrom::Start(0))?;
    let mut line = Vec::new();
    let (metadata, path) = index(BufReader::new((&mut source).take(len)), &mut line)?;
    let mut record = Record {
        title: metadata.title(),
        cwd: metadata.cwd,
        summary: None,
        turns: 0,
    };
    let mut pending = Pending::default();
    for (offset, size) in path {
        source.seek(SeekFrom::Start(offset))?;
        line.resize(size, 0);
        source.read_exact(&mut line)?;
        if line.last() != Some(&b'\n') {
            continue;
        }
        let Some(row) = object::<Row<'_>>(&line) else {
            continue;
        };
        match row.kind.as_deref() {
            Some("user") if row.is_compact_summary => record.summary = summary(&row),
            Some("user") => {
                let Some(text) = visible_user_text(&row) else {
                    continue;
                };
                if pending.has_assistant() && pending.emit(&mut record, emit).is_break() {
                    return Ok(record);
                }
                append(&mut pending.user, &text);
                pending.keep_timestamp(row.timestamp.unwrap_or_default());
            }
            Some("assistant") if !row.is_meta && !row.is_sidechain => pending.assistant(row),
            _ => {}
        }
    }
    let _ = pending.emit(&mut record, emit);
    Ok(record)
}

struct Entry {
    parent: Option<String>,
    position: (u64, usize),
}

fn index(mut input: impl BufRead, line: &mut Vec<u8>) -> io::Result<(Metadata, Vec<(u64, usize)>)> {
    let mut metadata = Metadata::default();
    let mut entries = Vec::new();
    let mut ids = HashMap::new();
    let mut main = BTreeSet::new();
    let mut tip = None;
    let mut offset = 0;
    loop {
        line.clear();
        let size = (&mut input).take(MAX_ROW_BYTES).read_until(b'\n', line)?;
        if line.last() != Some(&b'\n') {
            if size as u64 == MAX_ROW_BYTES {
                offset += size as u64 + input.skip_until(b'\n')? as u64;
                continue;
            }
            break;
        }
        let position = (offset, size);
        offset += size as u64;
        let Some(row) = object::<IndexRow>(line) else {
            continue;
        };
        let kind = row.kind.as_deref();
        metadata.observe(kind, row.cwd, row.custom_title, row.ai_title, line);
        let Some(id) = row.uuid else {
            continue;
        };
        let index = entries.len();
        ids.insert(id, index);
        entries.push(Some(Entry {
            parent: row.parent_uuid.or(row.logical_parent_uuid),
            position,
        }));
        if !row.is_sidechain {
            main.insert(index);
            if is_conversation(kind) {
                tip = Some(index);
            }
        }
    }

    let mut path = Vec::new();
    while let Some(index) = tip {
        let Some(entry) = entries.get_mut(index).and_then(Option::take) else {
            break;
        };
        path.push(entry.position);
        main.remove(&index);
        let Some(parent) = entry.parent else {
            break;
        };
        tip = ids
            .get(&parent)
            .copied()
            .filter(|&parent| entries.get(parent).is_some_and(Option::is_some))
            .or_else(|| main.range(..index).next_back().copied());
    }
    path.sort_unstable();
    Ok((metadata, path))
}

#[derive(Default)]
struct Pending {
    user: String,
    assistant: String,
    model: Option<String>,
    tools: Vec<(String, usize)>,
    started_at: Option<String>,
    completed_at: String,
}

impl Pending {
    fn has_assistant(&self) -> bool {
        !self.assistant.is_empty() || !self.tools.is_empty()
    }

    fn keep_timestamp(&mut self, time: String) {
        if self.started_at.is_none() {
            self.started_at = Some(time.clone());
        }
        self.completed_at = time;
    }

    fn assistant(&mut self, row: Row<'_>) {
        let Some(message) = row
            .message
            .and_then(|raw| object::<Message<'_>>(raw.get().as_bytes()))
        else {
            return;
        };
        let mut kept = false;
        for block in message.blocks() {
            match block.kind.as_deref() {
                Some("text") => {
                    if let Some(text) = block.text.filter(|text| !text.trim().is_empty()) {
                        append(&mut self.assistant, &text);
                        kept = true;
                    }
                }
                Some("tool_use") => {
                    if let Some(name) = block.name.and_then(clean_name) {
                        if let Some((_, count)) =
                            self.tools.iter_mut().find(|(tool, _)| *tool == name)
                        {
                            *count += 1;
                        } else {
                            self.tools.push((name, 1));
                        }
                        kept = true;
                    }
                }
                _ => {}
            }
        }
        if kept {
            if let Some(model) = message
                .model
                .filter(|model| model != "<synthetic>")
                .and_then(clean_name)
            {
                self.model = Some(model);
            }
            self.keep_timestamp(row.timestamp.unwrap_or_default());
        }
    }

    fn emit(
        &mut self,
        record: &mut Record,
        emit: &mut dyn FnMut(Turn) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        if self.user.is_empty() && !self.has_assistant() {
            return ControlFlow::Continue(());
        }
        let mut turn = std::mem::take(self);
        let footer = turn
            .model
            .into_iter()
            .chain(turn.tools.into_iter().map(|(name, count)| {
                if count > 1 {
                    format!("{name} ×{count}")
                } else {
                    name
                }
            }))
            .collect::<Vec<_>>()
            .join(" · ");
        if !footer.is_empty() {
            append(&mut turn.assistant, &format!("`{footer}`"));
        }
        record.turns += 1;
        emit(Turn {
            user: turn.user,
            assistant: turn.assistant,
            started_at: turn.started_at.unwrap_or_default(),
            completed_at: turn.completed_at,
        })
    }
}

fn append(output: &mut String, text: &str) {
    if !output.is_empty() {
        output.push_str("\n\n");
    }
    output.push_str(text);
}

fn clean_name(mut name: String) -> Option<String> {
    name.retain(|character| character != '`' && !character.is_control());
    (!name.is_empty()).then_some(name)
}

fn summary(row: &Row<'_>) -> Option<String> {
    let message: Message<'_> = object(row.message?.get().as_bytes())?;
    let mut text = String::new();
    for block in message
        .blocks()
        .filter(|block| block.kind.as_deref() == Some("text"))
    {
        if let Some(part) = block.text {
            append(&mut text, &part);
        }
    }
    if text.is_empty() {
        return None;
    }
    const LIMIT: usize = 16_000;
    if text.encode_utf16().take(LIMIT + 1).count() <= LIMIT {
        return Some(text);
    }
    let prefix = Utf16Prefix::new(text, LIMIT);
    Some(format!("{}\n[summary cut here]", prefix.utf8_for_hash()))
}
