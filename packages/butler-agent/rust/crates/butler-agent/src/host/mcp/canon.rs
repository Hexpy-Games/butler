//! Canon MCP tools; strict inputs and explicit response models.
mod approval;
mod args;
mod client;
use super::server::McpServer;
use butler_canon::store::{
    CanonActivity, CanonEpic, CanonPage, CanonPlan, CanonSpecBody, CanonTag,
};
use client::{Client, Error, component};
use rmcp::{
    RoleServer,
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    service::{ElicitationMode, RequestContext},
    tool, tool_router,
};
use serde_json::{Value, json};

fn result<T: serde::Serialize>(value: Result<T, Error>) -> CallToolResult {
    match value {
        Ok(v) => CallToolResult::success(vec![ContentBlock::text(json!(v).to_string())]),
        Err(e) => CallToolResult::error(vec![ContentBlock::text(json!({"error":e}).to_string())]),
    }
}
fn decode<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, Error> {
    serde_json::from_value(value)
        .map_err(|_| Error::new("permission", "캐논 응답을 확인해 주세요."))
}
fn required(value: Option<String>) -> Result<String, Error> {
    value
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::new("invalid_arguments", "ID를 지정해 주세요."))
}
#[tool_router(router=canon_router,vis="pub(super)")]
impl McpServer {
    #[tool(
        name = "canon_list",
        description = "List canon plans and epics; each epic names its specs. Follow cursor for further pages."
    )]
    async fn canon_list(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::List>,
    ) -> CallToolResult {
        result(
            async {
                let client = Client::local(self, &context).await?;
                let query = list_query(&args);
                decode::<CanonPage>(client.get(&format!("/canon/list?{query}")).await?)
            }
            .await,
        )
    }
    #[tool(
        name = "canon_get_epic",
        description = "Read a canon epic, its shared specs and recent activity."
    )]
    async fn canon_get_epic(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Epic>,
    ) -> CallToolResult {
        result(
            async {
                if args.issue_number.is_some() {
                    return Err(Error::new("not_linked", "연결된 이슈가 없습니다."));
                }
                if args.project.is_some() && args.epic_id.is_none() {
                    return Err(Error::new("invalid_arguments", "epic_id를 지정해 주세요."));
                }
                let client = Client::local(self, &context).await?;
                decode::<CanonEpic>(
                    client
                        .get(&format!(
                            "/canon/epics/{}",
                            component(&required(args.epic_id)?)
                        ))
                        .await?,
                )
            }
            .await,
        )
    }
    #[tool(
        name = "canon_get_spec",
        description = "Read shared canon specs: one by spec_id, or every spec of an epic by epic_id. Returns each body, criteria and revision."
    )]
    async fn canon_get_spec(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Spec>,
    ) -> CallToolResult {
        #[derive(serde::Serialize)]
        struct Specs {
            specs: Vec<CanonSpecBody>,
        }
        result(
            async {
                let client = Client::local(self, &context).await?;
                let ids = match (args.spec_id, args.epic_id) {
                    (Some(id), None) => vec![id],
                    (None, Some(epic)) => {
                        let epic: CanonEpic = decode(
                            client
                                .get(&format!("/canon/epics/{}", component(&epic)))
                                .await?,
                        )?;
                        let mut pending: Vec<_> = epic.specs.into_iter().rev().collect();
                        let mut ids = Vec::new();
                        while let Some(spec) = pending.pop() {
                            ids.push(spec.id);
                            pending.extend(spec.children.into_iter().rev());
                        }
                        ids
                    }
                    _ => {
                        return Err(Error::new(
                            "invalid_arguments",
                            "spec_id 또는 epic_id를 지정해 주세요.",
                        ));
                    }
                };
                let mut specs = Vec::new();
                for id in ids {
                    specs.push(decode::<CanonSpecBody>(
                        client
                            .get(&format!("/canon/specs/{}", component(&id)))
                            .await?,
                    )?);
                }
                Ok(Specs { specs })
            }
            .await,
        )
    }
    #[tool(
        name = "canon_update_epic_status",
        description = "Change a canon epic status using its current revision."
    )]
    async fn canon_update_epic_status(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Update>,
    ) -> CallToolResult {
        result(async {
            let client=Client::local(self,&context).await?;
            decode::<CanonEpic>(client.request(reqwest::Method::PATCH,&format!("/canon/epics/{}",component(&args.epic_id)),
                Some(json!({"expected_revision":args.expected_revision,"status":args.status}))).await?)
        }.await)
    }
    #[tool(
        name = "canon_comment_epic",
        description = "Add a comment to a canon epic."
    )]
    async fn canon_comment_epic(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Comment>,
    ) -> CallToolResult {
        #[derive(serde::Serialize, serde::Deserialize)]
        struct Comment {
            id: String,
            activity: Vec<CanonActivity>,
        }
        result(
            async {
                let client = Client::local(self, &context).await?;
                decode::<Comment>(
                    client
                        .request(
                            reqwest::Method::POST,
                            &format!("/canon/epics/{}/comments", component(&args.epic_id)),
                            Some(json!({"body":args.body})),
                        )
                        .await?,
                )
            }
            .await,
        )
    }
    #[tool(
        name = "canon_create_epic",
        description = "Create a canon epic in a plan or the project backlog."
    )]
    async fn canon_create_epic(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Create>,
    ) -> CallToolResult {
        result(async {
            if !(1..=256).contains(&args.title.chars().count()) {return Err(Error::new("invalid_arguments","제목은 1~256자로 입력해 주세요."));}
            let client=Client::local(self,&context).await?;
            let mut body = json!({"title":args.title,"description":args.description.unwrap_or_default(),"plan_id":args.plan_id,"tags":args.tag_ids.unwrap_or_default(),"assignee":args.assign_to_me.unwrap_or(false).then_some(butler_gateway::gateway::APP_PERSON_ID)});
            if let Some(priority) = args.priority {
                body["priority"] = json!(priority);
            }
            for (key, value) in [("branches", args.branches), ("commits", args.commits)] {
                if let Some(value) = value {
                    body[key] = json!(value);
                }
            }
            decode::<CanonEpic>(client.request(reqwest::Method::POST,&format!("/projects/{}/canon/epics",component(&args.project)),
                Some(body)).await?)
        }.await)
    }
    #[tool(
        name = "canon_create_plan",
        description = "Create a canon plan in a project."
    )]
    async fn canon_create_plan(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::CreatePlan>,
    ) -> CallToolResult {
        result(async {
            if !(1..=256).contains(&args.title.chars().count()) {
                return Err(Error::new("invalid_arguments", "제목은 1~256자로 입력해 주세요."));
            }
            let client = Client::local(self, &context).await?;
            decode::<CanonPlan>(client.request(reqwest::Method::POST,
                &format!("/projects/{}/canon/plans", component(&args.project)),
                Some(json!({"title":args.title,"description":args.description.unwrap_or_default(),"due_on":args.due_on}))).await?)
        }.await)
    }
    #[tool(
        name = "canon_list_tags",
        description = "List a project's canon tags (id, name, color)."
    )]
    async fn canon_list_tags(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Tags>,
    ) -> CallToolResult {
        result(
            async {
                let client = Client::local(self, &context).await?;
                let tags: Vec<CanonTag> = decode(
                    client
                        .get(&format!(
                            "/projects/{}/canon/tags",
                            component(&args.project)
                        ))
                        .await?,
                )?;
                Ok(json!({"tags": tags}))
            }
            .await,
        )
    }
    #[tool(
        name = "canon_create_tag",
        description = "Create a canon tag in a project. Names are unique per project, ignoring case."
    )]
    async fn canon_create_tag(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::CreateTag>,
    ) -> CallToolResult {
        result(
            async {
                let client = Client::local(self, &context).await?;
                decode::<CanonTag>(
                    client
                        .request(
                            reqwest::Method::POST,
                            &format!("/projects/{}/canon/tags", component(&args.project)),
                            Some(json!({"name": args.name, "color": args.color})),
                        )
                        .await?,
                )
            }
            .await,
        )
    }
    #[tool(
        name = "canon_edit_plan",
        description = "Edit a canon plan's title, description or due date using its current revision."
    )]
    async fn canon_edit_plan(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::EditPlan>,
    ) -> CallToolResult {
        result(
            async {
                let mut body = json!({"expected_revision":args.expected_revision});
                for (key, value) in [("title", args.title), ("description", args.description)] {
                    if let Some(value) = value {
                        body[key] = json!(value);
                    }
                }
                if let Some(due_on) = args.due_on {
                    body["due_on"] = json!(due_on);
                }
                if body.as_object().is_none_or(|body| body.len() == 1) {
                    return Err(Error::new(
                        "invalid_arguments",
                        "변경할 내용을 지정해 주세요.",
                    ));
                }
                let client = Client::local(self, &context).await?;
                decode::<CanonPlan>(
                    client
                        .request(
                            reqwest::Method::PATCH,
                            &format!("/canon/plans/{}", component(&args.plan_id)),
                            Some(body),
                        )
                        .await?,
                )
            }
            .await,
        )
    }
    #[tool(
        name = "canon_edit_epic",
        description = "Edit or move a canon epic using its current revision."
    )]
    async fn canon_edit_epic(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Edit>,
    ) -> CallToolResult {
        result(
            async {
                let mut body = json!({"expected_revision":args.expected_revision});
                for (key, value) in [
                    ("title", args.title),
                    ("description", args.description),
                    ("before_id", args.before_id),
                ] {
                    if let Some(value) = value {
                        body[key] = json!(value);
                    }
                }
                if let Some(plan) = args.plan_id {
                    body["plan_id"] = json!(plan);
                }
                if let Some(tags) = args.tag_ids {
                    body["tags"] = json!(tags);
                }
                if let Some(priority) = args.priority {
                    body["priority"] = json!(priority);
                }
                for (key, value) in [("branches", args.branches), ("commits", args.commits)] {
                    if let Some(value) = value {
                        body[key] = json!(value);
                    }
                }
                if body.as_object().is_none_or(|body| body.len() == 1) {
                    return Err(Error::new(
                        "invalid_arguments",
                        "변경할 내용을 지정해 주세요.",
                    ));
                }
                let client = Client::local(self, &context).await?;
                decode::<CanonEpic>(
                    client
                        .request(
                            reqwest::Method::PATCH,
                            &format!("/canon/epics/{}", component(&args.epic_id)),
                            Some(body),
                        )
                        .await?,
                )
            }
            .await,
        )
    }
    #[tool(
        name = "canon_get_proposal",
        description = "Read the outcome of a spec proposal this client made: applied, awaiting_approval, declined, superseded (replaced by a newer proposal) or stale (the spec changed first; read it again before proposing)."
    )]
    async fn canon_get_proposal(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Proposal>,
    ) -> CallToolResult {
        result(
            async {
                let client = Client::local(self, &context).await?;
                let row = client
                    .get(&format!(
                        "/canon/proposals/{}",
                        component(&args.proposal_id)
                    ))
                    .await?;
                Ok(approval::outcome(&row))
            }
            .await,
        )
    }
    #[tool(
        name = "canon_propose_spec_change",
        description = "Change a spec; the body replaces the whole spec (same Markdown as canon_propose_spec). Applied at once unless it removes or rewords a criterion or the epic is done/cancelled; then the user is asked: in this session if this client can show a prompt, otherwise in the Butler app (outcome awaiting_approval; read the result with canon_get_proposal)."
    )]
    async fn canon_propose_spec_change(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::Propose>,
    ) -> CallToolResult {
        result(async {
            let client = Client::local(self, &context).await?;
            let can_ask = context.peer.supported_elicitation_modes().contains(&ElicitationMode::Form);
            let created = client.request(reqwest::Method::POST, &format!("/canon/specs/{}/proposals", component(&args.spec_id)),
                Some(json!({"base_revision":args.base_revision,"body":args.body,"summary":args.summary,"can_ask":can_ask}))).await?;
            approval::settle(&client, &context, created).await
        }.await)
    }
    #[tool(
        name = "canon_propose_spec",
        description = "Add a spec to an epic. The body is Markdown: first line '# ' and the title; '## ' lines name parts; an acceptance criterion is a list item that starts with an ID such as 'VB-03', then its text. Applied at once unless the epic is done/cancelled; then the user is asked: in this session if this client can show a prompt, otherwise in the Butler app (outcome awaiting_approval; read the result with canon_get_proposal)."
    )]
    async fn canon_propose_spec(
        &self,
        context: RequestContext<RoleServer>,
        Parameters(args): Parameters<args::ProposeNew>,
    ) -> CallToolResult {
        result(
            async {
                let client = Client::local(self, &context).await?;
                let can_ask = context
                    .peer
                    .supported_elicitation_modes()
                    .contains(&ElicitationMode::Form);
                let created = client
                    .request(
                        reqwest::Method::POST,
                        &format!("/canon/epics/{}/specs", component(&args.epic_id)),
                        Some(json!({"body":args.body,"summary":args.summary,"can_ask":can_ask})),
                    )
                    .await?;
                approval::settle(&client, &context, created).await
            }
            .await,
        )
    }
}

fn list_query(args: &args::List) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in json!(args).as_object().into_iter().flatten() {
        if !value.is_null() {
            query.append_pair(
                key,
                &value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string()),
            );
        }
    }
    query.finish()
}
