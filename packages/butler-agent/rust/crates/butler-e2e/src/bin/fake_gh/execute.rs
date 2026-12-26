//! Runs a checked query over the world.

use serde_json::{Map, Value, json};

use super::query::{self, Document, Input, Selection};
use super::schema;

/// An object of the answer. Repositories are named by their world key.
enum Node {
    Query,
    RateLimit,
    Repository(String),
    Owner(String),
    Ref { repository: String, name: String },
    Comparison(u64),
    Commit { repository: String, oid: String },
    Pulls(Vec<(String, Value)>),
    Pull { repository: String, pull: Value },
}

/// The fields GitHub's schema never answers with null: a failure in one of
/// them nulls the object that holds it.
const NON_NULL: [&str; 13] = [
    "aheadBy",
    "baseRefName",
    "headRefName",
    "headRefOid",
    "isDraft",
    "nameWithOwner",
    "number",
    "oid",
    "pullRequests",
    "state",
    "title",
    "totalCount",
    "updatedAt",
];

enum Out {
    Scalar(Value),
    Object(Node),
    List(Vec<Node>),
    Null,
    NotFound(String),
}

struct Run<'a> {
    world: &'a Value,
    document: &'a Document,
    variables: &'a Value,
    errors: Vec<Value>,
}

/// The response body to the request `stdin` holds.
pub(crate) fn run(world: &Value, stdin: &str) -> Value {
    match prepare(stdin) {
        Ok((document, variables)) => {
            let mut run = Run {
                world,
                document: &document,
                variables: &variables,
                errors: Vec::new(),
            };
            let mut data = Map::new();
            let whole = run.select(&Node::Query, &document.selections, &[], &mut data);
            let data = if whole {
                Value::Object(data)
            } else {
                Value::Null
            };
            if run.errors.is_empty() {
                json!({"data": data})
            } else {
                json!({"data": data, "errors": run.errors})
            }
        }
        Err(message) => json!({"errors": [{"message": message}]}),
    }
}

fn prepare(stdin: &str) -> Result<(Document, Value), String> {
    let request: Value = serde_json::from_str(stdin).map_err(|error| error.to_string())?;
    let text = request["query"].as_str().ok_or("no query")?;
    let document = query::parse(text)?;
    schema::check(&document)?;
    let variables = request["variables"].clone();
    if let Some((name, _)) = document
        .variables
        .iter()
        .find(|(name, required)| *required && variables[name.as_str()].is_null())
    {
        return Err(format!(
            "Variable ${name} of a non-null type was not provided"
        ));
    }
    Ok((document, variables))
}

impl Node {
    fn kind(&self) -> &'static str {
        match self {
            Self::Query => "Query",
            Self::RateLimit => "RateLimit",
            Self::Repository(_) => "Repository",
            Self::Owner(_) => "Owner",
            Self::Ref { .. } => "Ref",
            Self::Comparison(_) => "Comparison",
            Self::Commit { .. } => "Commit",
            Self::Pulls(_) => "PullRequestConnection",
            Self::Pull { .. } => "PullRequest",
        }
    }
}

impl Run<'_> {
    fn value(&self, input: &Input) -> Value {
        match input {
            Input::Variable(name) => self.variables[name.as_str()].clone(),
            Input::Literal(value) => value.clone(),
            Input::List(items) => items.iter().map(|item| self.value(item)).collect(),
            Input::Object(fields) => Value::Object(
                fields
                    .iter()
                    .map(|(name, item)| (name.clone(), self.value(item)))
                    .collect(),
            ),
        }
    }

    fn select(
        &mut self,
        node: &Node,
        selections: &[Selection],
        path: &[Value],
        into: &mut Map<String, Value>,
    ) -> bool {
        let mut whole = true;
        let document = self.document;
        for selection in selections {
            match selection {
                Selection::Field {
                    alias,
                    name,
                    arguments,
                    selections,
                } => {
                    let arguments: Map<String, Value> = arguments
                        .iter()
                        .map(|(name, input)| (name.clone(), self.value(input)))
                        .collect();
                    let mut path = path.to_vec();
                    path.push(json!(alias));
                    let errors = self.errors.len();
                    let out = self
                        .failed(node, name, &arguments, &path)
                        .unwrap_or_else(|| self.resolve(node, name, &arguments));
                    let value = self.complete(out, selections, &path);
                    let lost = value.is_null() && self.errors.len() > errors;
                    whole &= !(lost && NON_NULL.contains(&name.as_str()));
                    merge(into, alias, value);
                }
                Selection::Spread(name) => {
                    if let Some(fragment) = document.fragments.get(name)
                        && fragment.on == node.kind()
                    {
                        whole &= self.select(node, &fragment.selections, path, into);
                    }
                }
                Selection::Inline { on, selections } => {
                    if on.as_deref().is_none_or(|on| on == node.kind()) {
                        whole &= self.select(node, selections, path, into);
                    }
                }
            }
        }
        whole
    }

    /// The error the world gives a field: its value is null. An error names the
    /// field, and may name the repository it is asked on and its arguments.
    fn failed(
        &mut self,
        node: &Node,
        name: &str,
        arguments: &Map<String, Value>,
        path: &[Value],
    ) -> Option<Out> {
        let listed = self.world["errors"].as_array()?;
        let wanted = listed.iter().find(|error| {
            let repository = match (&error["repository"], node) {
                (Value::Null, _) => true,
                (wanted, Node::Repository(key)) => *wanted == key.as_str(),
                _ => false,
            };
            let given = error["arguments"].as_object().into_iter().flatten();
            error["field"] == name
                && repository
                && given.into_iter().all(|(k, v)| arguments.get(k) == Some(v))
        })?;
        let mut error = json!({"type": wanted["type"], "message": "Something went wrong"});
        if wanted["pathless"] != true {
            error["path"] = json!(path);
        }
        self.errors.push(error);
        Some(Out::Null)
    }

    fn complete(&mut self, out: Out, selections: &[Selection], path: &[Value]) -> Value {
        match out {
            Out::Scalar(value) => value,
            Out::Null => Value::Null,
            Out::NotFound(message) => {
                self.errors
                    .push(json!({"type": "NOT_FOUND", "path": path, "message": message}));
                Value::Null
            }
            Out::Object(node) => {
                let mut object = Map::new();
                if self.select(&node, selections, path, &mut object) {
                    Value::Object(object)
                } else {
                    Value::Null
                }
            }
            Out::List(nodes) => nodes
                .into_iter()
                .enumerate()
                .map(|(index, node)| {
                    let mut path = path.to_vec();
                    path.push(json!(index));
                    self.complete(Out::Object(node), selections, &path)
                })
                .collect(),
        }
    }

    /// The world key of a visible repository; names ignore case as GitHub's do,
    /// and an old name of a renamed repository leads to the new one.
    fn visible(&self, name: &str) -> Option<String> {
        let (key, repository) = self.world["repositories"]
            .as_object()?
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))?;
        if let Some(renamed) = repository["renamed_to"].as_str() {
            return self.visible(renamed);
        }
        (repository["visible"] != false).then(|| key.clone())
    }

    fn repository(&self, name: &str) -> Out {
        self.visible(name).map_or_else(
            || Out::NotFound(format!("Could not resolve to a Repository '{name}'.")),
            |key| Out::Object(Node::Repository(key)),
        )
    }

    fn resolve(&self, node: &Node, name: &str, arguments: &Map<String, Value>) -> Out {
        let text = |key: &str| {
            arguments
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
        };
        if name == "__typename" {
            return Out::Scalar(json!(node.kind()));
        }
        match node {
            Node::Query if name == "rateLimit" => Out::Object(Node::RateLimit),
            Node::Query => self.repository(&format!("{}/{}", text("owner"), text("name"))),
            Node::RateLimit => Out::Scalar(match (&self.world["rate"][name], name) {
                (Value::Null, "resetAt") => json!("2099-01-01T00:00:00Z"),
                (Value::Null, "cost" | "used") => json!(1),
                (Value::Null, _) => json!(5000),
                (given, _) => given.clone(),
            }),
            Node::Repository(key) => self.of_repository(key, name, arguments),
            Node::Owner(login) => Out::Scalar(json!(login)),
            Node::Ref {
                repository,
                name: branch,
            } => match name {
                "name" => Out::Scalar(json!(branch)),
                "prefix" => Out::Scalar(json!("refs/heads/")),
                "target" => {
                    let oid = self.world["repositories"][repository]["branches"][branch].as_str();
                    oid.map_or(Out::Null, |oid| {
                        Out::Object(Node::Commit {
                            repository: repository.clone(),
                            oid: oid.to_owned(),
                        })
                    })
                }
                _ => self.compare(repository, text("headRef")),
            },
            Node::Comparison(ahead) => Out::Scalar(json!(ahead)),
            Node::Commit { repository, oid } => match name {
                "oid" => Out::Scalar(json!(oid)),
                _ => Out::Object(Node::Pulls(self.associated(repository, oid))),
            },
            Node::Pulls(pulls) => match name {
                "totalCount" => Out::Scalar(json!(pulls.len())),
                _ => Out::List(
                    pulls
                        .iter()
                        .map(|(repository, pull)| Node::Pull {
                            repository: repository.clone(),
                            pull: pull.clone(),
                        })
                        .collect(),
                ),
            },
            Node::Pull { repository, pull } => self.of_pull(repository, pull, name),
        }
    }

    fn of_repository(&self, key: &str, name: &str, arguments: &Map<String, Value>) -> Out {
        let repository = &self.world["repositories"][key];
        let (owner, short) = key.split_once('/').unwrap_or((key, ""));
        let branch = |name: &str| {
            Out::Object(Node::Ref {
                repository: key.to_owned(),
                name: name.to_owned(),
            })
        };
        match name {
            "nameWithOwner" => Out::Scalar(json!(key)),
            "name" => Out::Scalar(json!(short)),
            "url" => Out::Scalar(json!(format!("https://github.com/{key}"))),
            "isFork" => Out::Scalar(json!(repository["parent"].is_string())),
            "owner" => Out::Object(Node::Owner(owner.to_owned())),
            "parent" => repository["parent"]
                .as_str()
                .and_then(|parent| self.visible(parent))
                .map_or(Out::Null, |parent| Out::Object(Node::Repository(parent))),
            "defaultBranchRef" => repository["default"].as_str().map_or(Out::Null, branch),
            "ref" => {
                let wanted = arguments["qualifiedName"].as_str().unwrap_or_default();
                let wanted = wanted.strip_prefix("refs/heads/").unwrap_or(wanted);
                if repository["branches"][wanted].is_string() {
                    branch(wanted)
                } else {
                    Out::Null
                }
            }
            "object" => {
                let oid = arguments["oid"].as_str().unwrap_or_default();
                if exists(repository, oid) {
                    Out::Object(Node::Commit {
                        repository: key.to_owned(),
                        oid: oid.to_owned(),
                    })
                } else {
                    Out::Null
                }
            }
            "pullRequest" => {
                let number = &arguments["number"];
                pulls_of(repository)
                    .find(|pull| pull["number"] == *number)
                    .map_or_else(
                        || {
                            Out::NotFound(format!(
                                "Could not resolve to a PullRequest with the number of {number}."
                            ))
                        },
                        |pull| {
                            Out::Object(Node::Pull {
                                repository: key.to_owned(),
                                pull: pull.clone(),
                            })
                        },
                    )
            }
            _ => Out::Object(Node::Pulls(listed(key, repository, arguments))),
        }
    }

    fn compare(&self, key: &str, head: &str) -> Out {
        let repository = &self.world["repositories"][key];
        if repository["branches"][head].is_string() || exists(repository, head) {
            let ahead = repository["ahead"][head].as_u64().unwrap_or(0);
            Out::Object(Node::Comparison(ahead))
        } else {
            Out::NotFound(format!("Could not resolve the head ref '{head}'."))
        }
    }

    /// The pull requests with this head, and a merged one for a commit that
    /// arrived through a merge.
    fn associated(&self, key: &str, oid: &str) -> Vec<(String, Value)> {
        let repository = &self.world["repositories"][key];
        let mut pulls: Vec<(String, Value)> = pulls_of(repository)
            .filter(|pull| pull["headRefOid"] == oid)
            .map(|pull| (key.to_owned(), pull.clone()))
            .collect();
        let merged = repository["merged_commits"].as_array();
        if merged.is_some_and(|list| list.iter().any(|item| item == oid)) {
            pulls.push((key.to_owned(), json!({"state": "MERGED"})));
        }
        pulls
    }

    fn of_pull(&self, key: &str, pull: &Value, name: &str) -> Out {
        match name {
            "repository" => Out::Object(Node::Repository(key.to_owned())),
            "headRepository" => match pull.get("headRepository") {
                None => Out::Object(Node::Repository(key.to_owned())),
                Some(head) => head
                    .as_str()
                    .and_then(|head| self.visible(head))
                    .map_or(Out::Null, |head| Out::Object(Node::Repository(head))),
            },
            "isDraft" => Out::Scalar(json!(pull["isDraft"] == true)),
            "url" => Out::Scalar(json!(format!(
                "https://github.com/{key}/pull/{}",
                pull["number"]
            ))),
            _ => Out::Scalar(pull[name].clone()),
        }
    }
}

fn pulls_of(repository: &Value) -> impl Iterator<Item = &Value> {
    repository["pulls"].as_array().into_iter().flatten()
}

fn exists(repository: &Value, oid: &str) -> bool {
    let listed = repository["commits"]
        .as_array()
        .is_some_and(|list| list.iter().any(|item| item == oid));
    listed
        || repository["branches"]
            .as_object()
            .is_some_and(|branches| branches.values().any(|tip| tip == oid))
}

/// The `pullRequests` connection: filtered, ordered and cut as asked.
fn listed(key: &str, repository: &Value, arguments: &Map<String, Value>) -> Vec<(String, Value)> {
    let wanted = |argument: &str, field: &str, pull: &Value| match arguments.get(argument) {
        Some(Value::Array(any)) => any.contains(&pull[field]),
        Some(Value::Null) | None => true,
        Some(one) => *one == pull[field],
    };
    let mut pulls: Vec<&Value> = pulls_of(repository)
        .filter(|pull| {
            wanted("states", "state", pull)
                && wanted("headRefName", "headRefName", pull)
                && wanted("baseRefName", "baseRefName", pull)
        })
        .collect();
    let order = arguments.get("orderBy").cloned().unwrap_or_default();
    let by = if order["field"] == "UPDATED_AT" {
        "updatedAt"
    } else {
        "number"
    };
    pulls.sort_by_key(|pull| (pull[by].as_str().map(str::to_owned), pull[by].as_u64()));
    if order["direction"] == "DESC" {
        pulls.reverse();
    }
    let count = |name: &str| {
        arguments
            .get(name)
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
    };
    if let Some(last) = count("last") {
        pulls.drain(..pulls.len().saturating_sub(last));
    }
    pulls.truncate(count("first").unwrap_or(100));
    pulls
        .into_iter()
        .map(|pull| (key.to_owned(), pull.clone()))
        .collect()
}

fn merge(into: &mut Map<String, Value>, key: &str, value: Value) {
    match (into.get_mut(key), value) {
        (Some(Value::Object(old)), Value::Object(new)) => {
            for (key, value) in new {
                merge(old, &key, value);
            }
        }
        (_, value) => {
            into.insert(key.to_owned(), value);
        }
    }
}
