use std::{fmt::Write, io::Write as _, sync::Arc, time::Duration};

use butler_e2e::e2e::{
    HarnessError,
    events::LiveEvents,
    fixtures,
    gateway::expect_status,
    live,
    scenario::{Setup, turn_timeout},
};
use rusqlite::{Connection, params};
use serde_json::json;

use super::briefing_support::{Weather, advance};
use crate::memory_fixture;

const APPROVAL_TITLE: &str = "주문 페이지 고치기";
const APPROVAL_REPLY: &str = "버튼 너비를 화면에 맞게 고치고 iPhone과 Android 크기에서 확인했습니다. 사이트에 올리려면 승인이 필요합니다.";
const QUESTION: &str = "할인율을 10%와 15% 중 어느 쪽으로 할까요?";

#[tokio::test]
#[ignore = "LIVE tier"]
async fn briefing_samples() -> Result<(), HarnessError> {
    butler_e2e::gate!();
    let Some(provider) = live::gate("BRIEFING-SAMPLE")? else {
        return Ok(());
    };
    for (case, start, due, prior, prior_day, samples) in [
        (
            "busy",
            "2027-01-04T22:30:00.000Z",
            "2027-01-04T23:00:00.000Z",
            "2027-01-03T23:00:00.000Z",
            "2027-01-04",
            &[
                ("2027-01-04T23:00:00Z", Some(3), "cloudy"),
                ("2027-01-05T05:00:00Z", Some(6), "cloudy"),
                ("2027-01-05T06:00:00Z", None, "snow"),
                ("2027-01-05T12:00:00Z", Some(-2), "snow"),
            ][..],
        ),
        (
            "quiet",
            "2027-01-09T22:30:00.000Z",
            "2027-01-09T23:00:00.000Z",
            "2027-01-08T23:00:00.000Z",
            "2027-01-09",
            &[
                ("2027-01-09T23:00:00Z", Some(-4), "clearsky"),
                ("2027-01-10T05:00:00Z", Some(5), "clearsky"),
            ],
        ),
        (
            "special",
            "2026-12-19T23:00:00.000Z",
            "2026-12-31T23:00:00.000Z",
            "2026-12-30T23:00:00.000Z",
            "2026-12-31",
            &[
                ("2026-12-31T23:00:00Z", Some(-6), "cloudy"),
                ("2027-01-01T05:00:00Z", Some(1), "cloudy"),
            ],
        ),
        (
            "evening",
            "2027-01-05T08:30:00.000Z",
            "2027-01-05T09:00:00.000Z",
            "2027-01-04T23:00:00.000Z",
            "2027-01-05",
            &[],
        ),
    ] {
        let weather = Arc::<Weather>::default();
        let forecast = samples
            .iter()
            .map(|(time, temperature, code)| {
                json!({"time":time,"data":{
                    "instant":{"details":{"air_temperature":temperature}},
                    "next_1_hours":{"summary":{"symbol_code":code}}
                }})
            })
            .collect::<Vec<_>>();
        *weather.forecast.lock().unwrap() = Some(json!({"properties":{"timeseries":forecast}}));
        let mut setup = Setup::new(case)?
            .live(provider.clone())
            .env("TZ", "UTC")
            .env("BUTLER_E2E_APP_NOW", start)
            .env("BUTLER_WEATHER_URL", weather.serve().await?);
        let address = setup.clock_control()?;
        memory_fixture::initialize_empty(&setup.sandbox.data)?;
        if case == "special" {
            fixtures::embedding_assets(&setup.sandbox.data)?;
        }
        let s = setup.start().await?;
        let place = butler_runtime::almanac::search("Seoul", 1)?.remove(0);
        let times = if case == "evening" {
            &["08:00", "18:00"][..]
        } else {
            &["08:00"][..]
        };
        expect_status(
            &s.gw
                .patch(
                    "/settings",
                    json!({"timezone":"Asia/Seoul","language":"ko",
                        "briefing_place":place.id,"briefing_times":times,"briefing_enabled":false}),
                )
                .await?,
            200,
            "configure briefing during seeding",
        )?;
        if case == "special" {
            let response =
                s.gw.post("/sessions", json!({"kind":"chat","title":"가게를 연 날"}))
                    .await?;
            expect_status(&response, 201, "create memory chat")?;
            super::live_turn(
                &s,
                response.data()["session"]["id"].as_str().unwrap(),
                "1월 1일은 우리 가게 연 날이야. 2024년에 열었어.",
            )
            .await?;
            memory_fixture::settle(&s.sandbox.data).await?;
            advance(&address, "2026-12-31T22:30:00.000Z").await?;
        }
        let db = Connection::open(s.sandbox.data.join(butler_platform::data_paths::APP_DB))?;
        db.execute_batch(
            "INSERT OR IGNORE INTO app_briefing_install(id,lead_minutes) VALUES(1,1);",
        )?;
        db.execute("INSERT OR REPLACE INTO app_briefings(due_at,state,covered_until,sent_day) VALUES(?1,'sent',?1,?2)", params![prior,prior_day])?;
        seed(case, &s.sandbox.data, &db, due)?;
        drop(db);
        expect_status(
            &s.gw
                .patch("/settings", json!({"briefing_enabled":true}))
                .await?,
            200,
            "enable sample briefing",
        )?;
        let events = LiveEvents::subscribe(&s.gw, 0).await?;
        live::spend_turn()?;
        advance(&address, due).await?;
        let event = events
            .wait_for(Duration::from_secs(turn_timeout()), |event| {
                let message = &event["payload"]["message"];
                event["type"] == "message.created"
                    && message["initiated"]["kind"] == "briefing"
                    && message["created_at"].as_str().is_some_and(|at| at >= due)
            })
            .await
            .map_err(|_| HarnessError(format!("{case}: briefing did not arrive")))?;
        let message = &event["payload"]["message"];
        let sample = json!({"report":message["answer_blocks"][0]["spec"]["blocks"][0], "text":message["text"]}).to_string();
        let mut line = format!("BRIEFING-SAMPLE {case} ");
        for unit in sample.encode_utf16() {
            if unit < 128 {
                line.push(char::from(u8::try_from(unit).unwrap()));
            } else {
                write!(line, "\\u{unit:04x}").unwrap();
            }
        }
        live::report_line(&line);
        writeln!(std::io::stderr(), "{line}")?;
        s.finish().await?;
    }
    Ok(())
}

fn seed(
    case: &str,
    data: &std::path::Path,
    db: &Connection,
    due: &str,
) -> Result<(), HarnessError> {
    let at = chrono::DateTime::parse_from_rfc3339(due).unwrap() - chrono::Duration::minutes(20);
    let stamp = at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    match case {
        "busy" => {
            let btcc = Connection::open(data.join("agent-runtime/btcc.sqlite"))?;
            seed_chat(
                db,
                "order",
                APPROVAL_TITLE,
                "waiting_approval",
                Some("결제 버튼이 휴대폰에서 잘려 보여. 고쳐 줘."),
                APPROVAL_REPLY,
                &stamp,
            )?;
            seed_chat(
                db,
                "sale",
                "겨울 세일 안내문",
                "delivered",
                None,
                QUESTION,
                &stamp,
            )?;
            btcc.execute("INSERT INTO btcc_turns(turn_id,session_id,inbox_id,trigger_key,original_message_id,original_message,
                admission_snapshot_ref,model_selection_json,context_json,semantic_state,suspension_reason,revision,execution_fence)
                VALUES('order','order','order','order','order-user','','','{}','{}','admitted','authority_pending',0,0)", [])?;
            let question = json!({"questions":[{
                "id":"discount","eyebrow":"","title":QUESTION,"kind":"single","allow_custom":false,
                "options":[{"id":"ten","label":"10%"},{"id":"fifteen","label":"15%"}]
            }]});
            for (id, capability, decision, input, reason, alternative) in [
                (
                    "order",
                    "publish_page",
                    "pending",
                    "{}".to_owned(),
                    APPROVAL_REPLY,
                    None,
                ),
                (
                    "sale",
                    "ask_user",
                    "modified",
                    question.to_string(),
                    "",
                    Some(r#"{"status":"deferred"}"#),
                ),
            ] {
                btcc.execute("INSERT INTO btcc_authority_requests(request_id,request_ref,identity_sha256,owner_session_id,source_session_id,
                    source_turn_id,source_call_id,source_work_id,workspace_path,plan_revision_id,action_key,authority_generation,
                    capability,normalized_target,normalized_input_json,model_ref,reasoning_effort,category,reason,executable,
                    command_count,decision,schedule_client_message_id,schedule_input_text,private_alternative_input,outcome,created_at,updated_at)
                    VALUES(?1,?1,?1,?1,?1,?1,?1,?1,'','','',0,?2,'',?4,'','','reviewed_effect',?5,'',1,?3,?1,'',?6,'pending',?7,?7)",
                    params![id,capability,decision,input,reason,alternative,stamp])?;
            }
            seed_chat(
                db,
                "sales",
                "12월 매출 정리",
                "delivered",
                Some("12월 매출을 11월이랑 비교해서 표로 만들어 줘."),
                "매장별 표를 만들었습니다. 전체 매출은 11월보다 8% 늘었고, 온라인 매출은 18% 늘었습니다. 성수점만 3% 줄었습니다.",
                &stamp,
            )?;
            seed_chat(
                db,
                "contacts",
                "거래처 연락처 합치기",
                "delivered",
                Some("연락처 파일 세 개를 하나로 합쳐 줘."),
                "파일 3개를 합쳤고 겹치는 연락처 12개를 정리했습니다. 이메일이 없는 거래처가 4곳 남아 있습니다.",
                &stamp,
            )?;
            seed_epic(
                &btcc,
                at.timestamp_millis(),
                3,
                "메일 알림을 확인했습니다. 문자 알림이 남았습니다.",
            )?;
            let mail = json!({"from":{"display":"한빛인쇄"},"subject":"1월 인쇄 일정 안내",
                "snippet":"1월 8일까지 파일을 보내 주시면 1월 13일에 받으실 수 있습니다."});
            db.execute("INSERT INTO app_connector_events(event_id,connector,account,dedupe_key,arrived_at,received_at,data_json,lane)
                VALUES('mail','mail','mail','mail',?1,?2,?3,'later')", params![stamp,at.timestamp_millis(),mail.to_string()])?;
        }
        "special" => {
            seed_chat(
                db,
                "greeting",
                "새해 인사 문구",
                "delivered",
                Some("단골손님께 보낼 새해 인사 문구 써 줘."),
                "짧은 문구와 긴 문구를 하나씩 썼습니다. 짧은 문구는 문자로 보내기 좋은 길이입니다.",
                &stamp,
            )?;
        }
        "evening" => {
            seed_chat(
                db,
                "order",
                APPROVAL_TITLE,
                "delivered",
                Some("이제 올려 줘."),
                "새 페이지를 사이트에 올렸습니다. 휴대폰에서 주문부터 결제까지 되는 것을 확인했습니다.",
                &stamp,
            )?;
            let btcc = Connection::open(data.join("agent-runtime/btcc.sqlite"))?;
            seed_epic(
                &btcc,
                at.timestamp_millis(),
                4,
                "문자 알림을 켰습니다. 실제 주문으로 확인하는 일이 남았습니다.",
            )?;
            db.execute("INSERT INTO app_automations(id,title,prompt_body,target_kind,target_session_id,interval_seconds,state,
                last_run_at,last_run_state,run_count,consecutive_failure_count,created_at,updated_at)
                VALUES('stock',?1,?1,'session','general',86400,'paused',?2,'failed',1,1,?2,?2)",
                params!["재고 파일 확인", stamp])?;
            db.execute("INSERT INTO app_automation_runs(id,automation_id,target_session_id,state,trigger,started_at,completed_at)
                VALUES('stock','stock','general','failed','scheduled',?1,?1)", [&stamp])?;
        }
        _ => {}
    }
    Ok(())
}

fn seed_chat(
    db: &Connection,
    id: &str,
    title: &str,
    state: &str,
    request: Option<&str>,
    reply: &str,
    at: &str,
) -> Result<(), HarnessError> {
    db.execute(
        "INSERT INTO chats(id,title,kind,created_at,updated_at) VALUES(?1,?2,'chat',?3,?3)",
        params![id, title, at],
    )?;
    let user = request.map(|_| format!("{id}-user"));
    db.execute("INSERT INTO turns(id,chat_id,user_message_id,state,safe_status_label,created_at,updated_at)
        VALUES(?1,?1,?2,?3,?3,?4,?4)", params![id,user,state,at])?;
    for (role, body) in [("user", request), ("assistant", Some(reply))] {
        if let Some(body) = body {
            db.execute(
                "INSERT INTO messages(id,chat_id,turn_id,role,text,status,created_at,updated_at)
                VALUES(?1,?2,?2,?3,?4,'delivered',?5,?5)",
                params![format!("{id}-{role}"), id, role, body, at],
            )?;
        }
    }
    Ok(())
}

fn seed_epic(
    db: &Connection,
    at: i64,
    confirmed: usize,
    activity: &str,
) -> Result<(), HarnessError> {
    db.execute(
        "INSERT INTO canon_epics(id,project_id,title,origin,created_at,updated_at,created_by)
        VALUES('notifications','orders',?1,'board',?2,?2,'{}')",
        params!["새 주문 알림", at],
    )?;
    db.execute_batch(
        "INSERT INTO canon_spec_bodies(hash,body,bytes) VALUES('notifications',x'41',1);",
    )?;
    db.execute("INSERT INTO canon_spec_nodes(node_id,scope_kind,scope_ref,epic_id,concern_id,visibility,lifecycle,source,created_at,updated_at,created_by)
        VALUES('notifications','project','orders','notifications','notifications','canon','active','local',?1,?1,'{}')", [at])?;
    db.execute_batch("INSERT INTO canon_spec_revisions VALUES('notifications',1,'notifications','markdown','active');
        UPDATE canon_spec_nodes SET active_revision=1 WHERE node_id='notifications';
        UPDATE canon_epics SET spec_node_id='notifications' WHERE id='notifications';")?;
    for index in 1..=5 {
        db.execute(
            "INSERT INTO canon_spec_criteria VALUES('notifications',1,?1,'notifications',?1)",
            [format!("criterion-{index}")],
        )?;
    }
    db.execute("INSERT INTO canon_criterion_checks SELECT node_id,criterion_id,revision,text,'{}',?1 FROM canon_spec_criteria
        WHERE node_id='notifications' ORDER BY criterion_id LIMIT ?2", params![at,confirmed])?;
    db.execute(
        "INSERT INTO canon_activity(entity_id,actor_json,kind,summary,at)
        VALUES('notifications','{}','comment',?1,?2)",
        params![activity, at],
    )?;
    Ok(())
}
