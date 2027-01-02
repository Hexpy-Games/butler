use super::fixture::*;
use butler_e2e::e2e::{
    HarnessError, cassette::ResponseRecord, matching, provider::title_response,
    sanitize::Placeholders, scenario::Scenario,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const SOURCE_ID: &str = "tessellation";
const TITLE: &str = "Moonstone tessellation";
const USER: &str = "A celadon tile goes here.";
const ASSISTANT: &str = "The cornelian tile was aligned.";
const NEXT_USER: &str = "Check the aquamarine border.";
const NEXT_ASSISTANT: &str = "The malachite border is even.";
const SUMMARY: &str = "Lapis compaction notes.";
const EXCLUDED: [&str; 10] = [
    "sunstone-abandoned",
    "zircon-sidechain",
    "opal-thinking",
    "beryl-tool-input",
    "spinel-tool-output",
    "mica-image-bytes",
    "albite-hook-body",
    "rutile-rule",
    "gabbro-login-data",
    "jasper-first-draft",
];
const SECOND_USER_AT: &str = "2026-10-05T07:12:00.000Z";
const SECOND_ANSWER_AT: &str = "2026-10-05T07:13:00.000Z";
const CONTINUE: &str = "Continue checking the tile arrangement.";
const READ_PREFIX: &str = "Read the imported tile chat ";
const CONTROL_REPORT: &str = "The alabaster material report is ready.";

#[tokio::test]
async fn imported_conversation_continues() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let mut setup = setup("SESSION-IMPORT-CONTINUE")?.env("TZ", "UTC");
    let clock = setup.clock_control()?;
    let home = &setup.sandbox.home;
    let root = home.join("tiles");
    std::fs::create_dir_all(&root)?;
    let source = transcript(home, &root)?;
    let older = conversations(home, "older", &[1, 1])?;
    let mut originals = vec![(source.clone(), std::fs::read(source)?)];
    for (id, age) in older.iter().zip([45, 100]) {
        let path = home
            .join(".claude/projects/older")
            .join(format!("{id}.jsonl"));
        modified(&path, age)?;
        originals.push((path.clone(), std::fs::read(path)?));
    }
    super::super::write(
        home,
        ".claude/settings.json",
        &json!({
            "hooks":{"PreToolUse":[{"hooks":[{"type":"command","command":EXCLUDED[6]}]}]},
            "permissions":{"allow":[EXCLUDED[7]]}
        })
        .to_string(),
    );
    super::super::write(home, ".claude/.credentials.json", EXCLUDED[8]);

    super::super::write(home, ".claude/CLAUDE.md", super::super::CLAUDE_RULE);
    let s = setup.start().await?;
    let admin =
        super::super::AdminClient::new(s.gw.clone(), s.agent.launch.admin_credential().unwrap());
    for (suffix, expected) in [("?include_sessions=true", true), ("", false)] {
        let sources = super::super::call(&admin, &format!("sources{suffix}"), None).await?;
        let rows = sources["sources"].as_array().unwrap();
        let claude = rows.iter().find(|row| row["key"] == "claude-code").unwrap();
        assert_eq!(claude["conversations"], expected);
    }
    s.provider()?.set_chat_responder(respond);
    check_list(&s, &root, &older).await?;
    let before = s.provider()?.request_count();
    let memory_before = s.provider()?.memory_requests().len();
    let run = start(&s, &[SOURCE_ID.to_owned()]).await?;
    let result = finished(&s, &run).await?;
    for count in ["imported", "new_projects", "hooks", "permission_rules"] {
        assert_eq!(result[count], 1, "{result}");
    }
    assert_eq!(
        s.provider()?.request_count(),
        before,
        "importing called a model"
    );
    assert_eq!(s.provider()?.memory_requests().len(), memory_before);
    let marked = value(&s, "?source=claude-code&days=30", None).await?;
    assert_eq!(marked["conversations"][0]["id"], SOURCE_ID);
    assert_eq!(marked["conversations"][0]["imported"], true);
    let chat = chat_id(&s, SOURCE_ID)?;
    let (project, conversation_id) = check_import(&s, &chat, &root).await?;
    check_memory(&s, &conversation_id)?;
    check_briefing_prompts(&s, &project, &clock).await?;
    check_continuation(&s, &chat, &conversation_id).await?;
    for (path, bytes) in originals {
        assert_eq!(
            std::fs::read(&path)?,
            bytes,
            "source was changed: {}",
            path.display()
        );
    }
    assert_unstored(&s, &EXCLUDED)?;
    s.finish().await
}

fn transcript(home: &Path, root: &Path) -> Result<PathBuf, HarnessError> {
    let mut first = row(
        "user",
        "first",
        None,
        FIRST_AT,
        json!([
            {"type":"text","text":USER}, {"type":"image","source":{"type":"base64","data":EXCLUDED[5]}}
        ]),
    );
    first["cwd"] = json!(root);
    let off_path = |id, text| row("assistant", id, Some("first"), LAST_AT, text);
    let abandoned = off_path("abandoned", json!(EXCLUDED[0]));
    let mut side = off_path("side", json!(EXCLUDED[1]));
    side["isSidechain"] = json!(true);
    let mut answer = row(
        "assistant",
        "answer",
        Some("first"),
        LAST_AT,
        json!([
            {"type":"thinking","thinking":EXCLUDED[2]},
            {"type":"tool_use","name":"Bash","id":"tool-one","input":{"command":EXCLUDED[3]}},
            {"type":"tool_use","name":"Bash","id":"tool-two","input":{}},
            {"type":"text","text":ASSISTANT}
        ]),
    );
    answer["message"]["model"] = json!("claude-opus-5");
    let tool = row(
        "user",
        "result",
        Some("answer"),
        LAST_AT,
        json!([
            {"type":"tool_result","tool_use_id":"tool-one","content":EXCLUDED[4]}
        ]),
    );
    let mut compact = row("user", "compact", Some("result"), LAST_AT, json!(SUMMARY));
    compact["isCompactSummary"] = json!(true);
    let next = row(
        "user",
        "next",
        Some("compact"),
        SECOND_USER_AT,
        json!(NEXT_USER),
    );
    let last = row(
        "assistant",
        "last",
        Some("next"),
        SECOND_ANSWER_AT,
        json!(NEXT_ASSISTANT),
    );
    source_file(
        home,
        "tiles",
        SOURCE_ID,
        [
            json!({"type":"custom-title","customTitle":TITLE}),
            row("user", "draft", None, FIRST_AT, json!(EXCLUDED[9])),
            first,
            abandoned,
            side,
            answer,
            tool,
            compact,
            next,
            last,
        ],
    )
}

async fn check_list(s: &Scenario, root: &Path, older: &[String]) -> Result<(), HarnessError> {
    for (days, count) in [(30, 1), (90, 2), (0, 3)] {
        let list = value(s, &format!("?source=claude-code&days={days}"), None).await?;
        let rows = list["conversations"].as_array().unwrap();
        let ids: Vec<_> = rows.iter().map(|row| row["id"].as_str().unwrap()).collect();
        let expected: Vec<_> = std::iter::once(SOURCE_ID)
            .chain(older.iter().map(String::as_str))
            .take(count)
            .collect();
        assert_eq!(ids, expected);
        assert_eq!(
            rows[0],
            json!({"id":SOURCE_ID,"title":TITLE,"cwd":root,
            "first_at":FIRST_AT,"last_at":SECOND_ANSWER_AT,"imported":false})
        );
        assert!(
            list["folders"]
                .as_array()
                .unwrap()
                .contains(&json!({"path":root,"project":"new"}))
        );
    }
    Ok(())
}

async fn check_import(
    s: &Scenario,
    chat: &str,
    path: &Path,
) -> Result<(String, String), HarnessError> {
    let summary = s.gw.get("/project-sessions").await?;
    assert_eq!(summary.status, 200, "{}", summary.text);
    let session = summary.data()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|session| session["id"] == chat)
        .unwrap();
    assert_eq!(session["title"], TITLE);
    assert_eq!(session["created_at"], FIRST_AT);
    assert_eq!(session["updated_at"], SECOND_ANSWER_AT);
    let project = session["project_id"].as_str().unwrap().to_owned();
    let db = app(s)?;
    let workspace: String = db.query_row(
        "SELECT workspace_path FROM projects WHERE id=?1",
        [&project],
        |row| row.get(0),
    )?;
    assert_eq!(
        Path::new(&workspace),
        butler_platform::secure_fs::canonicalize(path)?
    );
    let conversation_id: String = db.query_row(
        "SELECT conversation_session_id FROM chats WHERE id=?1",
        [chat],
        |row| row.get(0),
    )?;

    let reply = view(s, chat).await?;
    assert_eq!(reply.status, 200, "{}", reply.text);
    assert_eq!(reply.data()["project_id"], project);
    let messages = s.gw.messages(chat).await?;
    let actual: Vec<_> = messages
        .iter()
        .map(|m| {
            (
                m["role"].as_str().unwrap(),
                m["text"].as_str().unwrap(),
                m["created_at"].as_str().unwrap(),
            )
        })
        .collect();
    let user = format!("{USER}\n\n[image]");
    let assistant = format!("{ASSISTANT}\n\n`claude-opus-5 · Bash ×2`");
    assert_eq!(
        actual,
        [
            ("user", user.as_str(), FIRST_AT),
            ("assistant", assistant.as_str(), LAST_AT),
            ("user", NEXT_USER, SECOND_USER_AT),
            ("assistant", NEXT_ASSISTANT, SECOND_ANSWER_AT),
        ]
    );
    assert_eq!(
        reply.data()["imported"],
        json!({"program":"Claude Code","turns":2,"summary":SUMMARY,
        "through_message_id":messages[3]["id"]})
    );
    Ok((project, conversation_id))
}

fn check_memory(s: &Scenario, id: &str) -> Result<(), HarnessError> {
    use butler_turn::conversation::{
        ConversationRole, ConversationSourceReader, ReadCognitionMessagesInput,
        decode_message_scalars,
    };
    let outcomes: i64 = conversation(s)?.query_row(
        "SELECT count(*) FROM conversation_turn_outcomes WHERE session_id=?1",
        [id],
        |row| row.get(0),
    )?;
    assert_eq!(outcomes, 0);
    let reader =
        ConversationSourceReader::open(&s.sandbox.data.join("runtime/conversation-store.sqlite"))
            .unwrap();
    let messages = reader
        .read_cognition_messages(&ReadCognitionMessagesInput {
            session_id: Some(id.to_owned()),
            roles: vec![ConversationRole::User, ConversationRole::Assistant],
            include_compacted: true,
            ..ReadCognitionMessagesInput::default()
        })
        .unwrap();
    let memory: Vec<_> = messages
        .iter()
        .flat_map(decode_message_scalars)
        .map(|scalar| scalar.text)
        .collect();
    reader.close().unwrap();
    for marker in [USER, ASSISTANT, NEXT_USER, NEXT_ASSISTANT, SUMMARY] {
        assert!(
            !memory.iter().any(|text| text.contains(marker)),
            "memory read {marker}"
        );
    }
    Ok(())
}

async fn check_continuation(s: &Scenario, chat: &str, id: &str) -> Result<(), HarnessError> {
    let before = s.provider()?.request_count();
    let (_, turn) = s.turn(chat, CONTINUE).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests_since(before);
    assert_eq!(requests.len(), 1, "{requests:?}");
    let prompt = requests[0].to_string();
    assert!(prompt.contains(
        "This conversation contains a record imported from another program (Claude Code)"
    ));
    for text in [USER, ASSISTANT, NEXT_USER, NEXT_ASSISTANT, SUMMARY] {
        assert!(prompt.contains(text), "{text} missing from continuation");
    }
    assert_eq!(prompt.matches(r" imported\n").count(), 2, "{prompt}");
    for marker in EXCLUDED {
        assert!(!prompt.contains(marker), "{marker} reached the model");
    }
    assert_eq!(s.gw.approval_requests(chat).await?, Vec::<Value>::new());

    let before = s.provider()?.request_count();
    let (_, turn) = s.turn("general", &format!("{READ_PREFIX}{id}")).await?;
    assert_eq!(turn["state"], "delivered", "{turn}");
    let requests = s.provider()?.requests_since(before);
    let result = requests
        .iter()
        .flat_map(|request| request["input"].as_array().into_iter().flatten())
        .find(|item| item["type"] == "function_call_output" && item["call_id"] == "read-import")
        .unwrap()["output"]
        .as_str()
        .unwrap();
    let result: Value = serde_json::from_str(result)?;
    let result = result.get("output").unwrap_or(&result);
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(result["outside_content"], true, "{result}");
    assert!(result.to_string().contains(USER), "{result}");
    Ok(())
}

async fn check_briefing_prompts(
    s: &Scenario,
    project: &str,
    clock: &str,
) -> Result<(), HarnessError> {
    let settings = s.gw.patch("/settings", json!({
        "timezone":"UTC","language":"en","briefing_enabled":true,"briefing_times":["08:00"],"briefing_place":null
    })).await?;
    assert_eq!(settings.status, 200, "{}", settings.text);
    let clock_command = crate::chats_initiated::support::clock;
    clock_command(clock, "2026-10-05T07:35:00.000Z").await?;
    clock_command(clock, "wake").await?;
    let made =
        s.gw.post(
            "/sessions",
            json!({"kind":"project","project_id":project,"title":"Alabaster control work"}),
        )
        .await?;
    assert_eq!(made.status, 201, "{}", made.text);
    let control = made.data()["session"]["id"].as_str().unwrap();
    let (_, turn) = s
        .turn(control, "Record the alabaster material report.")
        .await?;
    assert_eq!(turn["state"], "delivered", "{turn}");

    let before = s.provider()?.request_count();
    clock_command(clock, "2026-10-05T08:00:00.000Z").await?;
    clock_command(clock, "wake").await?;
    let daily = briefing_request(s, before, "<briefing-data>").await?;
    assert!(daily.contains("Alabaster control work"), "{daily}");
    assert_briefing_excludes_import(&daily);

    let path = format!("/projects/{project}/dashboard");
    let dashboard = s.gw.get(&path).await?;
    assert_eq!(dashboard.status, 200, "{}", dashboard.text);
    let revision = dashboard.data()["briefing"]["sourceRevision"]
        .as_str()
        .unwrap();
    let generation =
        s.gw.post(
            &format!("{path}/briefing"),
            json!({"sourceRevision":revision}),
        )
        .await?;
    assert_eq!(generation.status, 202, "{}", generation.text);
    let project_prompt = briefing_request(s, before, "Only cite supplied sourceIds").await?;
    assert!(project_prompt.contains(CONTROL_REPORT), "{project_prompt}");
    assert_briefing_excludes_import(&project_prompt);

    let statistics =
        s.gw.get(&format!("{path}/statistics?days=7&timezone=UTC"))
            .await?;
    assert_eq!(statistics.status, 200, "{}", statistics.text);
    let conversations: Vec<_> = statistics.data()["activity"]["buckets"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|bucket| bucket["values"]["conversations"].as_array().unwrap())
        .collect();
    assert_eq!(conversations.len(), 1);
    assert_eq!(
        statistics.data()["sources"][conversations[0].as_str().unwrap()]["session"]["id"],
        control
    );
    assert_briefing_excludes_import(&statistics.text);
    let work = s.gw.get("/work-status").await?;
    assert_eq!(work.status, 200, "{}", work.text);
    for text in [USER, ASSISTANT, NEXT_USER, NEXT_ASSISTANT, SUMMARY] {
        assert!(!work.text.contains(text), "{text} appeared in work status");
    }
    Ok(())
}

async fn briefing_request(
    s: &Scenario,
    before: usize,
    marker: &str,
) -> Result<String, HarnessError> {
    let provider = s.provider()?;
    tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Some(request) = provider
                .requests_since(before)
                .iter()
                .map(Value::to_string)
                .find(|request| request.contains(marker))
            {
                return request;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| HarnessError(format!("missing briefing request with {marker}")))
}

fn assert_briefing_excludes_import(request: &str) {
    for text in [TITLE, USER, ASSISTANT, NEXT_USER, NEXT_ASSISTANT, SUMMARY] {
        assert!(!request.contains(text), "{text} appeared in a work reader");
    }
}

fn respond(body: &Value) -> Option<ResponseRecord> {
    let task = crate::memory_scripts::task(body);
    let raw = task["data"].as_str().unwrap_or_default();
    if let Some(data) = raw
        .strip_prefix("<briefing-data>")
        .and_then(|data| data.strip_suffix("</briefing-data>"))
    {
        let parsed: Value = serde_json::from_str(data).unwrap();
        let items: Vec<_> = parsed["sections"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|section| section["items"].as_array().unwrap())
            .map(|item| json!({"ref":item["ref"],"text":"The material report is ready."}))
            .collect();
        return Some(title_response(
            &json!({"summary":"The tile workshop has a report ready.", "items":items}).to_string(),
        ));
    }
    if body["instructions"]
        .as_str()
        .is_some_and(|text| text.contains("Only cite supplied sourceIds"))
    {
        return Some(title_response(
            &json!({"introduction":"Review tile materials.",
            "position":{"title":"A report is ready","body":"Review the available material report.",
                "sourceIds":[task["sources"][0]["sourceId"]]},"suggestions":[]})
            .to_string(),
        ));
    }
    let key = matching::key("/v1/responses", body, &Placeholders::default());
    if let Some(id) = key.user_request.strip_prefix(READ_PREFIX) {
        return read_import(body, id).or_else(|| Some(title_response(CONTROL_REPORT)));
    }
    Some(title_response(CONTROL_REPORT))
}
