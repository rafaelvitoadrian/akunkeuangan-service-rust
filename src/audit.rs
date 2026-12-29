//! Audit trail: the request an entry belongs to, and the query parameters of
//! `/event/events`. The format follows the Java service; see docs/AUDIT.md.
use std::collections::HashMap;

pub const EVENT_TYPES: [&str; 5] =
    ["WEB_REQUEST", "INCOMING_MESSAGE", "SCHEDULED_EVENT", "SYSTEM_EVENT", "DATA_MIGRATION"];
pub const ENTRY_NAMES: [&str; 9] =
    ["START", "ERROR", "STOP", "WARN", "CREATED", "UPDATED", "DELETED", "RESULT", "SENDING"];
/// Used when `limit` is missing or below 1.
pub const DEFAULT_LIMIT: i64 = 1_000;
const MAX_LIMIT: i64 = 100_000;

/// The request being handled. Every change made while it runs belongs to one event.
#[derive(Clone, Debug)]
pub struct Origin {
    /// Also sent as `x-request-id` and written to the request log.
    pub id: String,
    pub path: String,
    /// Email of the signed-in user; `None` for login itself.
    pub actor: Option<String>,
    pub remote_host: Option<String>,
}
tokio::task_local! {
    /// Repository code reads this, so callers cannot forget to pass it along.
    pub static ORIGIN: Origin;
}

#[derive(Debug)]
pub enum BadQuery {
    /// Same answer as the Java service: 400 `{"response": ...}`.
    LimitTooLarge,
    Parameter(String),
}
impl BadQuery {
    pub const LIMIT_MESSAGE: &'static str =
        "You can request no more than 100000 entries. Change your limit parameter.";
}

/// Filters of `/event/events`. Text matches any part and ignores case.
#[derive(Debug, Default)]
pub struct EventQuery {
    pub event_id: Option<String>,
    pub event_name: Option<String>,
    pub event_types: Vec<String>,
    pub user_id: Option<String>,
    pub participant: Option<String>,
    pub from: Option<jiff::Timestamp>,
    pub to: Option<jiff::Timestamp>,
    pub entry_names: Vec<String>,
    pub entity_type: Option<String>,
    pub business_id: Option<String>,
    pub limit: i64,
}

fn value<'a>(params: &'a HashMap<String, String>, name: &str) -> Result<Option<&'a str>, BadQuery> {
    match params.get(name).map(|v| v.trim()).filter(|v| !v.is_empty()) {
        Some(v) if v.contains('\0') || v.chars().count() > 512 =>
            Err(BadQuery::Parameter(format!("{name} must be at most 512 characters of text"))),
        v => Ok(v),
    }
}

pub fn parse_limit(params: &HashMap<String, String>) -> Result<i64, BadQuery> {
    let Some(raw) = value(params, "limit")? else { return Ok(DEFAULT_LIMIT) };
    match raw.parse::<i64>() {
        Ok(limit) if limit > MAX_LIMIT => Err(BadQuery::LimitTooLarge),
        Ok(limit) if limit < 1 => Ok(DEFAULT_LIMIT),
        Ok(limit) => Ok(limit),
        Err(_) => Err(BadQuery::Parameter("limit must be a whole number".into())),
    }
}

impl EventQuery {
    pub fn parse(params: &HashMap<String, String>) -> Result<Self, BadQuery> {
        let text = |name: &str| value(params, name).map(|v| v.map(str::to_string));
        let set = |name: &str, allowed: &[&str]| -> Result<Vec<String>, BadQuery> {
            value(params, name)?.into_iter().flat_map(|v| v.split(',')).map(str::trim)
                .filter(|v| !v.is_empty())
                .map(|v| allowed.contains(&v).then(|| v.to_string()).ok_or_else(||
                    BadQuery::Parameter(format!("{name} must be one or more of {}", allowed.join(", ")))))
                .collect()
        };
        let time = |name: &str| value(params, name)?.map(|v| {
            // An unescaped "+07:00" arrives as " 07:00".
            v.replace(' ', "+").parse().map_err(|_| BadQuery::Parameter(
                format!("{name} must be a date and time with offset, such as 2026-12-29T00:00:00+07:00")))
        }).transpose();
        Ok(Self {
            event_id: text("eventId")?,
            event_name: text("eventName")?,
            event_types: set("eventType", &EVENT_TYPES)?,
            user_id: text("userId")?,
            participant: text("participantMainId")?,
            from: time("from")?,
            to: time("to")?,
            entry_names: set("entryName", &ENTRY_NAMES)?,
            entity_type: text("entityType")?,
            business_id: text("entryBusinessId")?,
            limit: parse_limit(params)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(pairs: &[(&str, &str)]) -> Result<EventQuery, BadQuery> {
        EventQuery::parse(&pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }

    #[test]
    fn event_filters_are_validated() {
        let query = parse(&[("eventType", "WEB_REQUEST,SYSTEM_EVENT"), ("entryName", "CREATED"),
            ("userId", " "), ("from", "2026-12-29T00:00:00 07:00"), ("limit", "0")]).unwrap();
        assert_eq!(query.event_types, ["WEB_REQUEST", "SYSTEM_EVENT"]);
        assert_eq!(query.user_id, None);
        assert_eq!(query.from.unwrap().to_string(), "2026-12-28T17:00:00Z");
        assert_eq!(query.limit, DEFAULT_LIMIT);
        assert_eq!(parse(&[("limit", "100000")]).unwrap().limit, 100_000);
        assert!(matches!(parse(&[("limit", "100001")]), Err(BadQuery::LimitTooLarge)));
        for (name, bad) in [("limit", "x"), ("from", "2026-12-29"), ("to", "now"),
            ("eventType", "WEB_REQUEST' OR 1=1"), ("entryName", "created"), ("userId", "a\0b")] {
            assert!(matches!(parse(&[(name, bad)]), Err(BadQuery::Parameter(m)) if m.starts_with(name)), "{name}");
        }
    }
}
