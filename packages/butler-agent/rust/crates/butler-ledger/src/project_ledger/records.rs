use serde_json::{Map, Value};

pub(super) fn frontmatter(raw: &str) -> Option<Value> {
    let header = raw.strip_prefix("---\n")?;
    let end = header.find("\n---")?;
    let mut data = Map::new();
    for line in butler_core::public_text::trim_js_whitespace(&header[..end]).split('\n') {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        if key.is_empty()
            || !key
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            continue;
        }
        data.insert(key.to_owned(), scalar(value));
    }
    Some(Value::Object(data))
}

fn scalar(value: &str) -> Value {
    let raw = butler_core::public_text::trim_js_whitespace(value);
    if raw.starts_with('"') && raw.ends_with('"') {
        return serde_json::from_str(raw)
            .unwrap_or_else(|_| Value::String(raw[1..raw.len().saturating_sub(1)].to_owned()));
    }
    let trimmed = raw.strip_prefix('\'').unwrap_or(raw);
    let trimmed = trimmed.strip_suffix('\'').unwrap_or(trimmed);
    match trimmed {
        "true" => Value::Bool(true),
        "false" => Value::Bool(false),
        _ if !trimmed.is_empty()
            && (trimmed.bytes().all(|byte| byte.is_ascii_digit())
                || (trimmed.starts_with('-')
                    && trimmed.len() > 1
                    && trimmed[1..].bytes().all(|byte| byte.is_ascii_digit()))) =>
        {
            let number = butler_core::json::number_from_string(trimmed);
            serde_json::Number::from_f64(number)
                .map(Value::Number)
                .unwrap_or(Value::Null)
        }
        _ => Value::String(trimmed.to_owned()),
    }
}

pub(super) fn frontmatter_body(raw: &str) -> String {
    frontmatter_body_ref(raw).to_owned()
}

pub(super) fn frontmatter_body_ref(raw: &str) -> &str {
    let Some(header) = raw.strip_prefix("---\n") else {
        return raw;
    };
    let Some(end) = header.find("\n---") else {
        return raw;
    };
    let body = &header[end + 4..];
    body.strip_prefix("\n\n")
        .or_else(|| body.strip_prefix('\n'))
        .unwrap_or(body)
}
