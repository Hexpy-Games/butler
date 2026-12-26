//! Reads what `gh api graphql --include` printed.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tokio::time::Instant;

use super::super::{
    Answer, Compared, Fact, Failure, OpenPull, Pull, PullState, Repository, Target, clean_title,
};
use super::{HOST, query::grouped};

/// Below this many points left, nothing more is asked until the limit resets.
const RESERVE: i64 = 1_000;
const FIRST_WAIT: Duration = Duration::from_secs(60);
const LONGEST_WAIT: Duration = Duration::from_secs(3_600);

/// The data of an answered request.
pub(super) struct Response {
    data: Value,
    errors: Vec<Value>,
    pub(super) pause_until: Option<Instant>,
}

/// A field of an answer; null when it is not there.
fn at<'a>(value: &'a Value, name: &str) -> &'a Value {
    value.get(name).unwrap_or(&Value::Null)
}

/// Every wait an answer asks for, or leads to, ends here: none is longer than
/// [`LONGEST_WAIT`].
fn after(wait: Duration) -> Instant {
    Instant::now() + wait.min(LONGEST_WAIT)
}

/// The time left until `epoch_seconds`.
fn until(epoch_seconds: u64) -> Instant {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    after(Duration::from_secs(epoch_seconds).saturating_sub(now))
}

fn limit_end(headers: &HashMap<String, &str>, backoff: &mut Option<Duration>) -> Instant {
    let number = |name: &str| headers.get(name).and_then(|value| value.parse().ok());
    if let Some(seconds) = number("retry-after") {
        return after(Duration::from_secs(seconds));
    }
    if let Some(reset) = number("x-ratelimit-reset") {
        return until(reset);
    }
    let wait = backoff.map_or(FIRST_WAIT, |last| (last * 2).min(LONGEST_WAIT));
    *backoff = Some(wait);
    after(wait)
}

/// The header block, a blank line and the JSON, whatever the exit code said.
pub(super) fn response(output: &str, backoff: &mut Option<Duration>) -> Result<Response, Failure> {
    let (head, body) = output
        .split_once("\r\n\r\n")
        .or_else(|| output.split_once("\n\n"))
        .ok_or(Failure::Unavailable)?;
    let mut lines = head.lines();
    let status: u16 = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|status| status.parse().ok())
        .ok_or(Failure::Unavailable)?;
    let headers: HashMap<String, &str> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim()))
        .collect();
    if status == 401 {
        return Err(Failure::SignedOut);
    }
    let mut body: Value = serde_json::from_str(body).unwrap_or_default();
    let errors = match body.get_mut("errors").map(Value::take) {
        Some(Value::Array(errors)) => errors,
        _ => Vec::new(),
    };
    let refused = status == 403
        && (headers.contains_key("retry-after")
            || headers.get("x-ratelimit-remaining") == Some(&"0"));
    if status == 429 || refused || errors.iter().any(|e| at(e, "type") == "RATE_LIMITED") {
        return Err(Failure::Limited {
            until: limit_end(&headers, backoff),
        });
    }
    let data = body.get_mut("data").map(Value::take).unwrap_or_default();
    if !data.is_object() {
        return Err(Failure::Unavailable);
    }
    *backoff = None;
    let rate = at(&data, "rateLimit");
    let pause_until = at(rate, "remaining")
        .as_i64()
        .filter(|remaining| *remaining < RESERVE)
        .and_then(|_| millis(at(rate, "resetAt")))
        .and_then(|reset| u64::try_from(reset / 1_000).ok())
        .map(until);
    Ok(Response {
        data,
        errors,
        pause_until,
    })
}

fn millis(time: &Value) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(time.as_str()?)
        .ok()
        .map(|time| time.timestamp_millis())
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// Whether the repository block `alias` is hidden from the user.
fn hidden(response: &Response, alias: &str) -> bool {
    response.errors.iter().any(|error| {
        matches!(at(error, "type").as_str(), Some("NOT_FOUND" | "FORBIDDEN"))
            && at(error, "path").as_array().is_some_and(|path| {
                path.len() == 1 && path.first().is_some_and(|part| part == alias)
            })
    })
}

/// The path of an error; empty when it names none.
fn path(error: &Value) -> &[Value] {
    at(error, "path").as_array().map_or(&[], Vec::as_slice)
}

/// Whether something other than absence went wrong for the target at `place`.
/// With `whole`, an error inside the target does not count: what is missing of
/// it shows when it is read.
fn failed(response: &Response, alias: &str, place: usize, whole: bool) -> bool {
    let names = [format!("t{place}"), format!("p{place}")];
    response.errors.iter().any(|error| {
        let path = path(error);
        at(error, "type") != "NOT_FOUND"
            && path.first().is_some_and(|part| part == alias)
            && !(whole && path.len() > 2)
            && path
                .iter()
                .any(|part| names.iter().any(|name| part == name.as_str()))
    })
}

/// Whether the block `alias`, or its parent, answered only in part, so that
/// nothing is certain about its branches. An error inside the parent may have
/// emptied all of it; a parent that is not visible has just no pull requests
/// to add.
fn partial(response: &Response, alias: &str) -> bool {
    response.errors.iter().any(|error| match path(error) {
        [] => true,
        [block] => block == alias,
        [block, field] if field == "parent" => {
            block == alias && !matches!(at(error, "type").as_str(), Some("NOT_FOUND" | "FORBIDDEN"))
        }
        [block, field, ..] => block == alias && field == "parent",
    })
}

/// Whether a null target says it is absent: an error without a path leaves
/// every null open, and a pull request is missing only when told so.
fn absent(response: &Response, alias: &str, place: usize, target: &Target) -> bool {
    if response.errors.iter().any(|error| path(error).is_empty()) {
        return false;
    }
    let name = format!("t{place}");
    !matches!(target, Target::Pull(_))
        || response.errors.iter().any(|error| {
            at(error, "type") == "NOT_FOUND"
                && matches!(path(error), [block, field]
                    if block == alias && field == name.as_str())
        })
}

/// `node` is a `P`; `owner` is the repository block it belongs to.
fn pull(node: &Value, owner: &Value) -> Option<Pull> {
    let state = match at(node, "state").as_str()? {
        "OPEN" if at(node, "isDraft") == true => PullState::Draft,
        "OPEN" => PullState::Open,
        "MERGED" => PullState::Merged,
        "CLOSED" => PullState::Closed,
        _ => return None,
    };
    let base = text(at(node, "baseRefName"))?;
    Some(Pull {
        number: at(node, "number").as_u64()?,
        repository: format!("{HOST}/{}", at(owner, "nameWithOwner").as_str()?),
        title: clean_title(at(node, "title").as_str()?),
        state,
        head: text(at(node, "headRefOid"))?,
        off_default: at(at(owner, "defaultBranchRef"), "name") != base.as_str(),
        base: clean_title(&base),
        head_repository: text(at(at(node, "headRepository"), "nameWithOwner")),
        closed_at: millis(at(node, "closedAt")),
        updated_at: millis(at(node, "updatedAt"))?,
    })
}

fn fact(node: &Value, place: usize, target: &Target) -> Option<Fact> {
    let found = at(node, &format!("t{place}"));
    Some(match target {
        Target::Branch(_) => {
            // Pull requests from this repository's branch, here or in the
            // repository it was forked from.
            let own = at(node, "nameWithOwner").as_str()?;
            let list = format!("p{place}");
            let pulls = [node, at(node, "parent")]
                .into_iter()
                .flat_map(|owner| {
                    let nodes = at(at(owner, &list), "nodes").as_array();
                    nodes
                        .into_iter()
                        .flatten()
                        .filter_map(|node| pull(node, owner))
                })
                .filter(|pull| {
                    pull.head_repository
                        .as_deref()
                        .is_some_and(|head| head.eq_ignore_ascii_case(own))
                })
                .collect();
            Fact::Branch {
                tip: text(at(at(found, "target"), "oid")),
                pulls,
                ahead: None,
            }
        }
        Target::Commit(_) => {
            let pulls = at(at(found, "associatedPullRequests"), "nodes").as_array();
            Fact::Commit {
                exists: at(found, "oid").is_string(),
                merged_pull: pulls
                    .into_iter()
                    .flatten()
                    .any(|pull| at(pull, "state") == "MERGED"),
                ahead: None,
            }
        }
        Target::Pull(_) if found.is_null() => Fact::Pull(None),
        Target::Pull(_) => Fact::Pull(Some(pull(found, node)?)),
    })
}

pub(super) fn read(asks: &[(Repository, Target)], response: &Response) -> Vec<Option<Answer>> {
    let mut answers = vec![None; asks.len()];
    for (index, (_, targets)) in grouped(asks).into_iter().enumerate() {
        let alias = format!("r{index}");
        let node = at(&response.data, &alias);
        for (place, target) in targets {
            let null = at(node, &format!("t{place}")).is_null();
            let answer = if node.is_null() {
                hidden(response, &alias).then_some(Answer::NoAccess)
            } else if failed(
                response,
                &alias,
                place,
                matches!(target, Target::Pull(_)) && !null,
            ) || (matches!(target, Target::Branch(_)) && partial(response, &alias))
                || (null && !absent(response, &alias, place, target))
            {
                None
            } else {
                fact(node, place, target).map(Answer::Fact)
            };
            if let Some(slot) = answers.get_mut(place) {
                *slot = answer;
            }
        }
    }
    answers
}

/// Whether an error leaves the comparison `name` of the block `alias` open:
/// one that names no path, the block, or the comparison, and is not absence.
fn unanswered(response: &Response, alias: &str, name: &str) -> bool {
    response.errors.iter().any(|error| {
        at(error, "type") != "NOT_FOUND"
            && match path(error) {
                [] => true,
                [block] => block == alias,
                [block, field, rest @ ..] => {
                    block == alias
                        && field == "defaultBranchRef"
                        && rest.first().is_none_or(|part| part == name)
                }
            }
    })
}

pub(super) fn compare(asks: &[(Repository, String)], response: &Response) -> Vec<Compared> {
    let mut answers = vec![Compared::NoAnswer; asks.len()];
    for (index, (_, heads)) in grouped(asks).into_iter().enumerate() {
        let alias = format!("r{index}");
        let branch = at(at(&response.data, &alias), "defaultBranchRef");
        for (place, _) in heads {
            let name = format!("c{place}");
            let compared = match at(at(branch, &name), "aheadBy").as_u64() {
                Some(ahead) => Compared::Ahead(Some(ahead > 0)),
                None if unanswered(response, &alias, &name) => Compared::NoAnswer,
                None => Compared::Ahead(None),
            };
            if let Some(slot) = answers.get_mut(place) {
                *slot = compared;
            }
        }
    }
    answers
}

/// A repository that is not visible has no pull requests to offer.
pub(super) fn open(response: &Response) -> Result<Vec<OpenPull>, Failure> {
    let node = at(&response.data, "r0");
    if node.is_null() {
        return if hidden(response, "r0") {
            Ok(Vec::new())
        } else {
            Err(Failure::Unavailable)
        };
    }
    let owner = at(node, "nameWithOwner")
        .as_str()
        .ok_or(Failure::Unavailable)?;
    let pulls = at(at(node, "pullRequests"), "nodes")
        .as_array()
        .ok_or(Failure::Unavailable)?;
    Ok(pulls
        .iter()
        .filter_map(|pull| {
            Some(OpenPull {
                number: at(pull, "number").as_u64()?,
                repository: format!("{HOST}/{owner}"),
                title: clean_title(at(pull, "title").as_str()?),
            })
        })
        .collect())
}
