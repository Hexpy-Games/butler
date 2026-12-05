//! Page citations with their visible answer context.
use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use serde_json::Value;
use unicode_segmentation::UnicodeSegmentation;

const LIMIT: usize = 12;

pub struct AnswerLink {
    pub url: String,
    pub label: String,
    pub note: Option<String>,
}

pub fn extract(markdown: &str, blocks: Option<&Value>) -> Vec<AnswerLink> {
    let (text, links) = inline_links(markdown);
    let mut sentences = text.split_sentence_bound_indices().peekable();
    let mut found = Vec::new();
    for (url, range) in links {
        let label = text[range.clone()].trim();
        let start = range.end - text[range].trim_start().len();
        while sentences
            .peek()
            .is_some_and(|(offset, sentence)| offset + sentence.len() <= start)
        {
            sentences.next();
        }
        let note = sentences
            .peek()
            .map(|(_, sentence)| sentence.trim())
            .filter(|sentence| !sentence.is_empty());
        let label = if label.is_empty() {
            url.clone()
        } else {
            label.to_owned()
        };
        found.push(AnswerLink {
            url,
            label,
            note: note.map(str::to_owned),
        });
    }
    if let Some(blocks) = blocks {
        super::answer_blocks::walk(blocks, &mut |item| {
            if found.len() < LIMIT
                && let Some(url) = item["source"].as_str().and_then(page_url)
            {
                let label = item["title"].as_str().unwrap_or(&url).to_owned();
                found.push(AnswerLink {
                    url,
                    label,
                    note: None,
                });
            }
        });
    }
    found
}

fn inline_links(markdown: &str) -> (String, Vec<(String, std::ops::Range<usize>)>) {
    let mut text = String::new();
    let mut links = Vec::new();
    let mut link = None;
    for event in Parser::new(markdown) {
        match event {
            Event::Start(Tag::Link { dest_url, .. }) if links.len() < LIMIT => {
                link = page_url(&dest_url).map(|url| (url, text.len()));
            }
            Event::End(TagEnd::Link) => {
                if let Some((url, start)) = link.take() {
                    links.push((url, start..text.len()));
                }
            }
            Event::Text(part) | Event::Code(part) => text.push_str(&part),
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item | TagEnd::CodeBlock,
            )
            | Event::Rule => text.push('\n'),
            _ => {}
        }
    }
    (text, links)
}

fn page_url(value: &str) -> Option<String> {
    let url = url::Url::parse(value).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.into())
}
