//! Complete stdout lines of a background command, kept bounded until someone takes them.

/// Lines and bytes kept at a time; output after that is only marked as cut.
pub const LINE_LIMIT: usize = 50;
/// The text bytes of [`LINE_LIMIT`] lines together.
pub const LINE_BYTES: usize = 8 * 1024;

/// One stdout line and its byte range in the combined log.
#[derive(Clone, Debug)]
pub struct Line {
    /// The line without its line ending.
    pub text: String,
    /// The log offset of its first byte.
    pub start: u64,
    /// The log offset after its newline.
    pub end: u64,
}

/// The kept lines and the log range left out after them.
#[derive(Clone, Debug, Default)]
pub struct Lines {
    /// The lines, oldest first.
    pub kept: Vec<Line>,
    /// The log range of the output left out.
    pub cut: Option<(u64, u64)>,
}

impl Lines {
    /// Whether there is neither a line nor a cut.
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty() && self.cut.is_none()
    }
    /// The log offset after everything held here.
    pub fn end(&self) -> u64 {
        let kept = self.kept.last().map_or(0, |line| line.end);
        kept.max(self.cut.map_or(0, |cut| cut.1))
    }
    fn push(&mut self, line: Line, whole: bool) {
        let bytes: usize = self.kept.iter().map(|line| line.text.len()).sum();
        if !whole
            || self.cut.is_some()
            || self.kept.len() >= LINE_LIMIT
            || bytes + line.text.len() > LINE_BYTES
        {
            self.cut = Some((self.cut.map_or(line.start, |cut| cut.0), line.end));
        } else {
            self.kept.push(line);
        }
    }
    /// Drops what a read of the log from `cursor` returned: the bytes `from..to`.
    pub(super) fn forget(&mut self, cursor: u64, from: u64, to: u64) {
        self.kept.retain(|line| line.start < from || line.end > to);
        if let Some((start, end)) = self.cut
            && cursor <= start
            && to > start
        {
            self.cut = (end > to).then_some((to, end));
        }
    }
}

/// Splits the stdout stream into lines.
#[derive(Default)]
pub(super) struct Splitter {
    pub(super) lines: Lines,
    partial: Vec<u8>,
    start: Option<u64>,
    long: bool,
}

impl Splitter {
    /// `offset` is the log offset of `bytes[0]`. Returns whether a line ended.
    pub(super) fn feed(&mut self, bytes: &[u8], offset: u64) -> bool {
        let mut ended = false;
        for (at, &byte) in (offset..).zip(bytes) {
            let start = *self.start.get_or_insert(at);
            if byte == b'\n' {
                let raw = self.partial.strip_suffix(b"\r").unwrap_or(&self.partial);
                let line = Line {
                    text: String::from_utf8_lossy(raw).into_owned(),
                    start,
                    end: at + 1,
                };
                self.lines.push(line, !self.long);
                self.partial.clear();
                self.start = None;
                self.long = false;
                ended = true;
            } else if self.partial.len() < LINE_BYTES {
                self.partial.push(byte);
            } else {
                self.long = true;
            }
        }
        ended
    }
}
