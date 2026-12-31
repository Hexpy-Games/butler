use std::collections::BTreeMap;

use butler_runtime::{almanac, capabilities::report_block::ReportItem};
use chrono::{DateTime, Duration, FixedOffset, NaiveDate, NaiveDateTime};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{
    AppApplication, AppStorageError, BriefingSpecialDay, Gate,
    sources::{Item, Section, reference},
    wording,
};
use crate::gateway::application::message_visibility::owner_visible;

const SQL: fn(rusqlite::Error) -> AppStorageError = AppStorageError::sqlite;

#[derive(Serialize, Deserialize)]
struct Today {
    day: NaiveDate,
    place_id: Option<String>,
    forecast: Vec<ForecastSample>,
    special_days: Option<Vec<BriefingSpecialDay>>,
}

#[derive(Serialize, Deserialize)]
struct ForecastSample {
    time: DateTime<FixedOffset>,
    temperature: Option<f64>,
    condition: Option<(String, i64)>,
    precipitation: bool,
}

pub(super) async fn read(
    app: &AppApplication,
    gate: &Gate,
    due: &str,
    local: NaiveDateTime,
    place: Option<String>,
    has_work: bool,
) -> Option<Section> {
    let key = due.to_owned();
    let (raw, not_asked): (Option<String>, bool) = app
        .storage
        .read(move |db| {
            db.query_row(
                "SELECT today_json,
            EXISTS(SELECT 1 FROM app_briefing_install WHERE id=1 AND place_asked_at IS NULL)
            FROM app_briefings WHERE due_at=?1 AND state='pending'",
                [key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .map_err(SQL)
        })
        .await
        .ok()?;

    let no_place = place.is_none();
    let (reports, candidates) = collect(app, gate, due, local, place, has_work, raw).await?;
    let mut items: Vec<_> = reports
        .into_iter()
        .map(|report| Item {
            facts: json!({"text": report.text, "condition": report.condition}),
            report,
        })
        .collect();
    let ko = gate.language.starts_with("ko");
    if let Some(candidates) = candidates.filter(|items| !items.is_empty()) {
        items.extend(
            app.storage
                .read(move |db| Ok(special_days(db, candidates, ko)))
                .await
                .unwrap_or_default(),
        );
    }
    if no_place && not_asked {
        let (title, text) = if ko {
            ("지역", "지역을 정하면 날씨와 공휴일도 알립니다.")
        } else {
            ("Place", "Choose a place to get weather and holidays.")
        };
        let mut item = Item::new("place", "place".into(), title.into(), None, Value::Null);
        item.report.text = Some(text.into());
        items.push(item);
    }
    (!items.is_empty()).then_some(Section {
        key: "today",
        omitted: 0,
        items,
    })
}

async fn collect(
    app: &AppApplication,
    gate: &Gate,
    due: &str,
    local: NaiveDateTime,
    place: Option<String>,
    has_work: bool,
    raw: Option<String>,
) -> Option<(Vec<ReportItem>, Option<Vec<BriefingSpecialDay>>)> {
    let day = local.date();
    let today = raw
        .and_then(|raw| serde_json::from_str::<Today>(&raw).ok())
        .filter(|today| today.day == day);
    let fresh = today.is_none();
    let mut today = today.unwrap_or(Today {
        day,
        place_id: None,
        forecast: Vec::new(),
        special_days: None,
    });
    let fetch = fresh || today.place_id != place;
    if fetch {
        today.place_id = place.clone();
        today.forecast.clear();
    }
    let items = match place {
        Some(id) => almanac(app, gate, due, day, id, &mut today.forecast, fetch).await,
        None => Vec::new(),
    };
    let send = has_work || !items.is_empty();
    let recall = send && today.special_days.is_none();
    if recall {
        today.special_days = Some(
            app.dependencies
                .briefing
                .special_days(day, gate.language.clone())
                .await
                .unwrap_or_default(),
        );
    }
    if fetch || recall {
        let key = due.to_owned();
        let raw = serde_json::to_string(&today).ok()?;
        let _ = app
            .storage
            .execute(move |db| {
                db.execute(
                    "UPDATE app_briefings SET today_json=?2 WHERE due_at=?1 AND state='pending'",
                    params![key, raw],
                )
                .map_err(SQL)?;
                Ok(())
            })
            .await;
    }
    send.then_some((items, today.special_days))
}

async fn almanac(
    app: &AppApplication,
    gate: &Gate,
    due: &str,
    day: NaiveDate,
    id: String,
    samples: &mut Vec<ForecastSample>,
    fetch: bool,
) -> Vec<ReportItem> {
    let Some(place) = tokio::task::spawn_blocking(move || almanac::find(&id))
        .await
        .ok()
        .and_then(Result::ok)
        .flatten()
    else {
        return Vec::new();
    };
    let ko = gate.language.starts_with("ko");
    let country = place.country.clone();
    let zone = gate.tz.clone();
    let from = due.max(&gate.now).to_owned();
    let forecast = async {
        if fetch {
            app.dependencies
                .briefing
                .weather(place.lat, place.lon)
                .await
                .ok()
                .flatten()
        } else {
            None
        }
    };
    let (holidays, forecast) = tokio::join!(
        tokio::task::spawn_blocking(move || almanac::on(&country, day)),
        forecast,
    );
    let mut items = holidays
        .ok()
        .and_then(Result::ok)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, holiday)| {
            let name = if ko { holiday.ko } else { holiday.en };
            let mut item = Item::new(
                "holiday",
                format!("holiday-{}", index + 1),
                name.unwrap_or(holiday.native),
                None,
                Value::Null,
            )
            .report;
            item.state = holiday
                .public
                .then(|| if ko { "공휴일" } else { "Holiday" }.into());
            item
        })
        .collect::<Vec<_>>();
    let mut cached = std::mem::take(samples);
    if let Ok((parsed, item)) = tokio::task::spawn_blocking(move || {
        let zone = butler_platform::time_zone::zone_rules(&zone)
            .ok()
            .and_then(|bytes| tz::TimeZone::from_tz_data(&bytes).ok());
        let item = zone.and_then(|zone| {
            if let Some(forecast) = forecast {
                cached = forecast_samples(&forecast, &zone, day);
            }
            weather(&cached, &place, &zone, &from, day, ko)
        });
        (cached, item)
    })
    .await
    {
        *samples = parsed;
        items.extend(item);
    }
    items
}

fn special_days(
    db: &rusqlite::Connection,
    candidates: Vec<BriefingSpecialDay>,
    ko: bool,
) -> Vec<Item> {
    let Ok(mut query) = db.prepare_cached(concat!(
        "SELECT m.chat_id,m.id FROM app_owned_messages m WHERE m.id=(SELECT user_message_id FROM turns WHERE id=?1) AND ",
        owner_visible!(),
    )) else {
        return Vec::new();
    };
    candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            let (chat, message) = query
                .query_row([candidate.turn_id], |row| Ok((row.get(0)?, row.get(1)?)))
                .ok()?;
            let title = if ko { "특별한 날" } else { "Special day" };
            let mut item = Item::new(
                "special_day",
                format!("special-day-{}", index + 1),
                title.into(),
                None,
                json!({"excerpt": candidate.excerpt}),
            );
            item.report.reference = Some(butler_runtime::capabilities::report_block::ReportRef {
                session_id: Some(chat),
                message_id: Some(message),
                ..reference()
            });
            Some(item)
        })
        .collect()
}

fn weather(
    forecast: &[ForecastSample],
    place: &almanac::Place,
    zone: &tz::TimeZone,
    from: &str,
    day: NaiveDate,
    ko: bool,
) -> Option<ReportItem> {
    let from = DateTime::parse_from_rfc3339(from).ok()?;
    let midnight = day.succ_opt()?.and_hms_opt(0, 0, 0)?;
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    let mut first = None;
    let mut precipitation: Option<(DateTime<chrono::FixedOffset>, NaiveDateTime, &str, &str)> =
        None;
    let mut coverage = BTreeMap::new();
    for sample in forecast {
        let at = sample.time;
        let offset = zone.find_local_time_type(at.timestamp()).ok()?.ut_offset();
        let local = at
            .naive_utc()
            .checked_add_signed(Duration::seconds(i64::from(offset)))?;
        if at < from || local.date() != day {
            continue;
        }
        first = Some(first.map_or(at, |previous: DateTime<_>| previous.min(at)));
        if let Some(value) = sample.temperature {
            low = low.min(value);
            high = high.max(value);
        }
        let Some((code, span)) = &sample.condition else {
            continue;
        };
        let (condition, title, _) = wording::weather(ko, code);
        *coverage.entry((condition, title)).or_insert(0) +=
            (midnight - local).num_seconds().min(span * 3600);
        if sample.precipitation && precipitation.is_none_or(|(earliest, ..)| at < earliest) {
            precipitation = Some((at, local, condition, title));
        }
    }
    let first = first?;
    if !low.is_finite() || !high.is_finite() {
        return None;
    }
    let (condition, title, later) = if let Some((at, local, condition, title)) = precipitation {
        (condition, title, (at > first).then_some(local))
    } else {
        let ((condition, title), _) = coverage.into_iter().max_by_key(|(_, seconds)| *seconds)?;
        (condition, title, None)
    };
    let city = if ko { &place.ko.name } else { &place.en.name };
    let text = later.map_or_else(|| city.clone(), |at| wording::weather_from(ko, city, at));
    let degrees = |c: f64| {
        if place.fahrenheit {
            c.mul_add(1.8, 32.0)
        } else {
            c
        }
        .round()
            + 0.0
    };
    let mut item = Item::new("weather", "weather".into(), title.into(), None, Value::Null).report;
    item.condition = Some(condition.into());
    item.state = Some(format!("{}° / {}°", degrees(low), degrees(high)));
    item.text = Some(text);
    Some(item)
}

fn forecast_samples(forecast: &Value, zone: &tz::TimeZone, day: NaiveDate) -> Vec<ForecastSample> {
    forecast
        .pointer("/properties/timeseries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|sample| {
            let time = DateTime::parse_from_rfc3339(sample["time"].as_str()?).ok()?;
            let offset = zone
                .find_local_time_type(time.timestamp())
                .ok()?
                .ut_offset();
            let local = time
                .naive_utc()
                .checked_add_signed(Duration::seconds(i64::from(offset)))?;
            if local.date() != day {
                return None;
            }
            let symbol = weather_symbol(sample);
            Some(ForecastSample {
                time,
                temperature: sample
                    .pointer("/data/instant/details/air_temperature")
                    .and_then(Value::as_f64),
                condition: symbol.map(|(code, span)| (code.into(), span)),
                precipitation: symbol.is_some_and(|(code, _)| wording::weather(false, code).2),
            })
        })
        .collect()
}

fn weather_symbol(sample: &Value) -> Option<(&str, i64)> {
    let symbol = |period| {
        sample
            .pointer(period)
            .and_then(Value::as_str)
            .filter(|code| !code.is_empty())
    };
    symbol("/data/next_1_hours/summary/symbol_code")
        .map(|code| (code, 1))
        .or_else(|| symbol("/data/next_6_hours/summary/symbol_code").map(|code| (code, 6)))
}
