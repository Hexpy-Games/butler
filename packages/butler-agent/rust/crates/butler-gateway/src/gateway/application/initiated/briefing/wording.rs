use chrono::{NaiveDateTime, Timelike};

pub(super) fn label(language: &str) -> &'static str {
    if language.starts_with("ko") {
        "브리핑"
    } else {
        "Briefing"
    }
}

pub(super) fn group(language: &str, key: &str) -> &'static str {
    let (ko, en) = match key {
        "today" => ("오늘", "Today"),
        "decide" => ("결정할 일", "To decide"),
        "chats" => ("작업한 대화", "Conversations"),
        "epics" => ("과제", "Epics"),
        "schedules" => ("예약 작업", "Schedules"),
        "mail" => ("확인할 메일", "Mail to check"),
        _ => return "",
    };
    if language.starts_with("ko") { ko } else { en }
}

pub(super) fn decision(language: &str, kind: &str) -> &'static str {
    let (ko, en) = match kind {
        "approval" => ("승인", "Approval"),
        "question" => ("질문", "Question"),
        _ => return "",
    };
    if language.starts_with("ko") { ko } else { en }
}

pub(super) fn state(language: &str, state: &str) -> &'static str {
    let (ko, en) = match state {
        "delivered" => ("끝남", "Done"),
        "failed" | "runtime_fault" => ("실패", "Failed"),
        "cancelled" => ("멈춤", "Stopped"),
        _ => ("진행 중", "In progress"),
    };
    if language.starts_with("ko") { ko } else { en }
}

pub(super) fn epic_state(language: &str, state: &str) -> &'static str {
    let (ko, en) = match state {
        "planned" => ("예정", "Planned"),
        "in_progress" => ("진행 중", "In progress"),
        "in_review" => ("검토 중", "In review"),
        "blocked" => ("막힘", "Blocked"),
        "done" => ("완료", "Done"),
        "cancelled" => ("취소됨", "Cancelled"),
        _ => return "",
    };
    if language.starts_with("ko") { ko } else { en }
}

pub(super) fn more(language: &str, count: u64) -> String {
    if language.starts_with("ko") {
        format!("외 {count}개")
    } else {
        format!("{count} more")
    }
}

pub(super) fn weather(ko: bool, code: &str) -> (&'static str, &'static str, bool) {
    let (condition, korean, english, wet) = if code.contains("thunder") {
        ("thunder", "천둥", "Thunder", true)
    } else if code.contains("sleet") {
        ("sleet", "진눈깨비", "Sleet", true)
    } else if code.contains("snow") {
        ("snow", "눈", "Snow", true)
    } else if code.contains("rain") {
        ("rain", "비", "Rain", true)
    } else if code.contains("fog") {
        ("fog", "안개", "Fog", false)
    } else if code.contains("clearsky") || code.contains("fair") {
        ("clear", "맑음", "Clear", false)
    } else {
        ("cloudy", "흐림", "Cloudy", false)
    };
    (condition, if ko { korean } else { english }, wet)
}

pub(super) fn clock(ko: bool, at: NaiveDateTime) -> String {
    let (pm, hour) = at.hour12();
    let minute = at.minute();
    if ko {
        let period = if pm { "오후" } else { "오전" };
        if minute == 0 {
            format!("{period} {hour}시")
        } else {
            format!("{period} {hour}시 {minute}분")
        }
    } else {
        let period = if pm { "PM" } else { "AM" };
        if minute == 0 {
            format!("{hour} {period}")
        } else {
            format!("{hour}:{minute:02} {period}")
        }
    }
}

pub(super) fn moment(ko: bool, at: NaiveDateTime) -> String {
    let time = clock(ko, at);
    if ko {
        format!("{} {time}", at.format("%-m월 %-d일"))
    } else {
        format!("{}, {time}", at.format("%b %-d"))
    }
}

pub(super) fn weather_from(ko: bool, city: &str, at: NaiveDateTime) -> String {
    let time = clock(ko, at);
    if ko {
        format!("{city} · {time}부터")
    } else {
        format!("{city} · from {time}")
    }
}
