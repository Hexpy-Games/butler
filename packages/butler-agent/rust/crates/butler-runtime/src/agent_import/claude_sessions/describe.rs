use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};

use super::rows::{DescribeRow, Row, is_conversation, object};
use super::user_text::visible_user_text;

const HEAD_BYTES: u64 = 1024 * 1024;
const TAIL_BYTES: u64 = 64 * 1024;

/// Metadata sampled from the beginning and end of a conversation.
pub struct Description {
    /// Custom title, AI title, or first line of visible user text.
    pub title: Option<String>,
    /// First working directory seen.
    pub cwd: Option<String>,
    /// Timestamp of the first conversation row seen.
    pub first_at: Option<String>,
    /// Timestamp of the last conversation row seen.
    pub last_at: Option<String>,
}

/// Samples session metadata within the supplied byte length.
/// Returns no description for empty or SDK conversations.
///
/// # Errors
///
/// Returns an error if the stream cannot be read or positioned.
pub fn describe<R: Read + Seek>(mut source: R, len: u64) -> io::Result<Option<Description>> {
    source.seek(SeekFrom::Start(0))?;
    let mut sample = Sample::default();
    let mut line = Vec::new();
    let head_end = sample.scan(
        BufReader::new((&mut source).take(len.min(HEAD_BYTES))),
        &mut line,
        true,
    )?;
    if !sample.sdk && head_end < len {
        let tail_start = len.saturating_sub(TAIL_BYTES);
        let start = if tail_start > head_end {
            tail_start - 1
        } else {
            head_end
        };
        source.seek(SeekFrom::Start(start))?;
        let mut tail = BufReader::new(source.take(len - start));
        if tail_start > head_end {
            tail.skip_until(b'\n')?;
        }
        sample.last_at = None;
        sample.scan(tail, &mut line, false)?;
    }
    Ok((sample.seen && !sample.sdk).then(|| Description {
        title: sample.metadata.title(),
        cwd: sample.metadata.cwd,
        first_at: sample.first_at,
        last_at: sample.last_at,
    }))
}

#[derive(Default)]
struct Sample {
    metadata: Metadata,
    seen: bool,
    sdk: bool,
    first_at: Option<String>,
    last_at: Option<String>,
}

impl Sample {
    fn scan(&mut self, mut input: impl BufRead, line: &mut Vec<u8>, head: bool) -> io::Result<u64> {
        let mut offset = 0;
        loop {
            line.clear();
            let size = input.read_until(b'\n', line)?;
            if line.last() != Some(&b'\n') {
                break;
            }
            offset += size as u64;
            let Some(row) = object::<DescribeRow>(line) else {
                continue;
            };
            let kind = row.kind.as_deref();
            if is_conversation(kind) {
                if !self.seen {
                    self.seen = true;
                    self.sdk = row
                        .entrypoint
                        .is_some_and(|entry| entry.starts_with("sdk-"));
                    if self.sdk {
                        break;
                    }
                    self.first_at.clone_from(&row.timestamp);
                }
                self.last_at = row.timestamp;
            }
            self.metadata
                .observe(kind, row.cwd, row.custom_title, row.ai_title, line);
            if head && self.metadata.cwd.is_some() && self.metadata.first_user.is_some() {
                break;
            }
        }
        Ok(offset)
    }
}

#[derive(Default)]
pub(super) struct Metadata {
    pub(super) cwd: Option<String>,
    custom: Option<String>,
    ai: Option<String>,
    first_user: Option<String>,
}

impl Metadata {
    pub(super) fn observe(
        &mut self,
        kind: Option<&str>,
        cwd: Option<String>,
        custom: Option<String>,
        ai: Option<String>,
        line: &[u8],
    ) {
        if self.cwd.is_none() {
            self.cwd = cwd;
        }
        match kind {
            Some("custom-title") if custom.is_some() => self.custom = custom,
            Some("ai-title") if ai.is_some() => self.ai = ai,
            Some("user") if self.first_user.is_none() => {
                self.first_user = object::<Row<'_>>(line)
                    .and_then(|row| visible_user_text(&row))
                    .and_then(|text| {
                        text.lines()
                            .map(str::trim)
                            .find(|line| !line.is_empty())
                            .map(title_prefix)
                    });
            }
            _ => {}
        }
    }

    pub(super) fn title(&self) -> Option<String> {
        self.custom
            .as_deref()
            .or(self.ai.as_deref())
            .or(self.first_user.as_deref())
            .map(title_prefix)
    }
}

fn title_prefix(title: &str) -> String {
    title.chars().take(80).collect()
}
