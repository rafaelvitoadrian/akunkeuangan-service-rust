//! Optional filtering, sorting and pagination for the list endpoints.
//!
//! A request without any of these parameters never reaches this module, so the
//! legacy response stays byte-identical. Field names are fixed here; values from
//! the request are only compared in memory or sent to PostgreSQL as bind values.

use anyhow::{Context, Result};
use rust_decimal::Decimal;
use serde_json::{json, Map, Value};
use std::{cmp::Ordering, collections::HashMap, str::FromStr};

pub const DEFAULT_LIMIT: i64 = 25;
pub const MAX_LIMIT: i64 = 200;
const MAX_SEARCH_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Transactions,
    Categories,
    Accounts,
    Users,
}

impl List {
    /// JSON fields that `search` looks at: the ones the mobile client searches.
    pub fn search_fields(self) -> &'static [&'static str] {
        match self {
            List::Transactions => &["name", "description", "internalreference", "externalreference", "nominal"],
            List::Categories => &["category_name"],
            List::Accounts => &["name", "accountNumber", "description"],
            List::Users => &["name", "email", "username"],
        }
    }
    /// Accepted `sort_by` values. The first one is the default.
    fn sort_fields(self) -> &'static [&'static str] {
        match self {
            List::Transactions => &["transactionDate", "nominal", "name"],
            List::Categories => &["createdDate", "category_name", "category_type"],
            List::Accounts => &["id", "name", "accountNumber", "saldo"],
            List::Users => &["id", "name", "email", "username"],
        }
    }
    /// Income/expense parameter, named after the JSON field it filters.
    fn direction_field(self) -> Option<&'static str> {
        match self {
            List::Transactions => Some("jenis"),
            List::Categories => Some("category_type"),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListQuery {
    pub list: List,
    pub search: Option<String>,
    /// 1 = income, 2 = expense.
    pub direction: Option<i64>,
    pub category_id: Option<i64>,
    /// Inclusive `YYYY-MM-DD` days of `transactionDate` as the API returns it.
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub sort_by: &'static str,
    pub descending: bool,
    /// Page number (from 1) and page size.
    pub page: Option<(i64, i64)>,
}

/// Rows of one response plus the members added next to `data`.
pub struct Listing {
    pub rows: Vec<Value>,
    pub extra: Map<String, Value>,
}

fn integer(name: &str, raw: &str, max: i64) -> Result<i64, String> {
    raw.parse::<i64>().ok().filter(|v| (1..=max).contains(v)).ok_or_else(|| {
        if max == i64::MAX { format!("{name} must be a positive integer") }
        else { format!("{name} must be an integer between 1 and {max}") }
    })
}

fn day(name: &str, raw: &str) -> Result<String, String> {
    // The round trip rejects forms such as 2026-1-5.
    jiff::civil::Date::strptime("%Y-%m-%d", raw).ok()
        .filter(|d| d.year() >= 1900 && d.strftime("%Y-%m-%d").to_string() == raw)
        .map(|_| raw.to_string())
        .ok_or_else(|| format!("{name} must be a YYYY-MM-DD date from 1900 on"))
}

impl ListQuery {
    /// `Ok(None)`: no list parameter was sent, use the legacy response.
    /// `Err`: a parameter is invalid; the message names it but not its value.
    /// An empty value counts as not sent.
    pub fn parse(list: List, params: &HashMap<String, String>) -> Result<Option<Self>, String> {
        let get = |name: &str| params.get(name).map(|v| v.trim()).filter(|v| !v.is_empty());

        let search = get("search").map(|raw| {
            if raw.contains('\0') || raw.chars().count() > MAX_SEARCH_CHARS {
                return Err(format!("search must be at most {MAX_SEARCH_CHARS} characters of text"));
            }
            Ok(raw.to_string())
        }).transpose()?;
        let direction = list.direction_field()
            .and_then(|name| get(name).map(|raw| (name, raw)))
            .map(|(name, raw)| match raw {
                "1" => Ok(1),
                "2" => Ok(2),
                _ => Err(format!("{name} must be 1 (income) or 2 (expense)")),
            }).transpose()?;

        let transactions = list == List::Transactions;
        let transaction_param = |name: &str| if transactions { get(name) } else { None };
        let category_id = transaction_param("category_id")
            .map(|raw| integer("category_id", raw, i64::MAX)).transpose()?;
        let date_from = transaction_param("date_from").map(|raw| day("date_from", raw)).transpose()?;
        let date_to = transaction_param("date_to").map(|raw| day("date_to", raw)).transpose()?;
        if let (Some(from), Some(to)) = (&date_from, &date_to) {
            if from > to { return Err("date_from must not be after date_to".into()); }
        }

        let fields = list.sort_fields();
        let sort_by = get("sort_by").map(|raw| {
            fields.iter().copied().find(|field| *field == raw)
                .ok_or_else(|| format!("sort_by must be one of: {}", fields.join(", ")))
        }).transpose()?;
        let order = get("sort_order").map(|raw| match raw.to_ascii_lowercase().as_str() {
            "asc" => Ok(false),
            "desc" => Ok(true),
            _ => Err("sort_order must be asc or desc".to_string()),
        }).transpose()?;

        let page = get("page").map(|raw| integer("page", raw, i64::from(i32::MAX))).transpose()?;
        let limit = get("limit").map(|raw| integer("limit", raw, MAX_LIMIT)).transpose()?;
        let page = (page.is_some() || limit.is_some())
            .then(|| (page.unwrap_or(1), limit.unwrap_or(DEFAULT_LIMIT)));

        if search.is_none() && direction.is_none() && category_id.is_none() && date_from.is_none()
            && date_to.is_none() && sort_by.is_none() && order.is_none() && page.is_none() {
            return Ok(None);
        }
        let sort_by = sort_by.unwrap_or(fields[0]);
        Ok(Some(Self {
            list, search, direction, category_id, date_from, date_to, sort_by,
            // Newest first for dates, as in the legacy lists; A-Z for the rest.
            descending: order.unwrap_or(sort_by.ends_with("Date")),
            page,
        }))
    }

    /// Reports use the transaction filters only: no search, sorting or pages.
    pub fn parse_report(params: &HashMap<String, String>) -> Result<Self, String> {
        let filters = ["date_from", "date_to", "jenis", "category_id"].into_iter()
            .filter_map(|name| Some((name.to_string(), params.get(name)?.clone()))).collect();
        Ok(Self::parse(List::Transactions, &filters)?.unwrap_or(Self {
            list: List::Transactions, search: None, direction: None, category_id: None, date_from: None,
            date_to: None, sort_by: List::Transactions.sort_fields()[0], descending: true, page: None,
        }))
    }

    pub fn offset(&self) -> Option<(i64, i64)> {
        self.page.map(|(page, limit)| (limit, (page - 1) * limit))
    }

    pub fn pagination(&self, total: i64) -> Option<Value> {
        self.page.map(|(page, limit)| json!({
            "page": page, "limit": limit, "total": total, "total_pages": (total + limit - 1) / limit,
        }))
    }

    fn matches(&self, row: &Value) -> bool {
        if let Some(needle) = &self.search {
            let needle = needle.to_lowercase();
            let found = self.list.search_fields().iter().map(|field| &row[*field])
                .chain(std::iter::once(&row["category"]["category_name"]))
                .any(|value| match value {
                    Value::String(text) => text.to_lowercase().contains(&needle),
                    Value::Number(number) => number.to_string().contains(&needle),
                    _ => false,
                });
            if !found { return false; }
        }
        if let (Some(field), Some(direction)) = (self.list.direction_field(), self.direction) {
            if number(&row[field]) != Some(direction as f64) { return false; }
        }
        if self.category_id.is_some() && row["category"]["id"].as_i64() != self.category_id {
            return false;
        }
        if self.date_from.is_some() || self.date_to.is_some() {
            // Undated rows never match a date filter.
            let Some(day) = row["transactionDate"].as_str().and_then(|v| v.get(..10)) else { return false };
            if self.date_from.as_deref().is_some_and(|from| day < from)
                || self.date_to.as_deref().is_some_and(|to| day > to) { return false; }
        }
        true
    }

    fn compare(&self, a: &Value, b: &Value) -> Ordering {
        let (left, right) = (sort_value(a, self.sort_by), sort_value(b, self.sort_by));
        let order = match (left.is_null(), right.is_null()) {
            (true, true) => Ordering::Equal,
            // Missing values stay last in either direction.
            (true, false) => return Ordering::Greater,
            (false, true) => return Ordering::Less,
            (false, false) => match (left.as_str(), right.as_str()) {
                (Some(left), Some(right)) => left.to_lowercase().cmp(&right.to_lowercase()),
                _ => number(left).partial_cmp(&number(right)).unwrap_or(Ordering::Equal),
            },
        }.then_with(|| sort_value(a, "id").as_i64().cmp(&sort_value(b, "id").as_i64()));
        if self.descending { order.reverse() } else { order }
    }

    /// Filter rows that are already in memory. PostgreSQL transaction lists use
    /// SQL instead, because one account can hold far more rows than one page.
    pub fn apply(&self, mut rows: Vec<Value>) -> Result<Listing> {
        rows.retain(|row| self.matches(row));
        rows.sort_by(|a, b| self.compare(a, b));
        let mut extra = Map::new();
        if let Some(pagination) = self.pagination(rows.len() as i64) {
            extra.insert("pagination".into(), pagination);
            if self.list == List::Transactions {
                extra.insert("summary".into(), summary(&total(&rows, 1)?, &total(&rows, 2)?));
            } else if self.list == List::Accounts {
                // null when the total does not fit; the list itself stays usable.
                let saldo = sum(rows.iter().map(|row| &row["saldo"])).ok();
                extra.insert("summary".into(), json!({"saldo": super::json_shape::fmt_decimal(saldo.as_deref())}));
            }
        }
        if let Some((limit, offset)) = self.offset() {
            rows = rows.into_iter().skip(offset as usize).take(limit as usize).collect();
        }
        Ok(Listing { rows, extra })
    }
}

/// Totals of every matching transaction, not only of the returned page.
pub fn summary(income: &str, expense: &str) -> Value {
    json!({
        "income": super::json_shape::fmt_decimal(Some(income)),
        "expense": super::json_shape::fmt_decimal(Some(expense)),
    })
}

fn total(rows: &[Value], direction: i64) -> Result<String> {
    sum(rows.iter().filter(|row| number(&row["jenis"]) == Some(direction as f64)).map(|row| &row["nominal"]))
}

fn sum<'a>(mut amounts: impl Iterator<Item = &'a Value>) -> Result<String> {
    amounts.try_fold(Decimal::ZERO, |sum, amount| {
        if amount.is_null() { return Ok(sum); }
        sum.checked_add(Decimal::from_str(&amount.to_string())?).context("total overflow")
    }).map(|sum| sum.to_string())
}

/// For comparison only; amounts are never returned through this conversion.
fn number(value: &Value) -> Option<f64> {
    value.as_number()?.to_string().parse().ok()
}

fn sort_value<'a>(row: &'a Value, field: &str) -> &'a Value {
    match &row[field] {
        // User models carry their ID only inside the lifecycle.
        Value::Null if field == "id" => &row["lifecycleEntity"]["identEntity"],
        value => value,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(list: List, query: &[(&str, &str)]) -> Result<Option<ListQuery>, String> {
        ListQuery::parse(list, &query.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect())
    }
    fn ids(query: &[(&str, &str)], rows: &Value) -> Vec<i64> {
        parse(List::Transactions, query).unwrap().unwrap().apply(rows.as_array().unwrap().clone()).unwrap()
            .rows.iter().map(|row| row["id"].as_i64().unwrap()).collect()
    }

    #[test]
    fn requests_without_list_parameters_keep_the_legacy_response() {
        assert_eq!(parse(List::Transactions, &[("idAkun", "1"), ("unknown", "x")]), Ok(None));
        assert_eq!(parse(List::Transactions, &[("search", " "), ("page", "")]), Ok(None));
        // Transaction-only parameters mean nothing to the other lists.
        assert_eq!(parse(List::Accounts, &[("date_from", "nonsense"), ("jenis", "9")]), Ok(None));
    }

    #[test]
    fn invalid_values_are_rejected_without_echoing_them() {
        for (name, value) in [
            ("page", "0"), ("page", "-1"), ("page", "1.5"), ("page", "99999999999999999999"),
            ("limit", "0"), ("limit", "201"), ("limit", "abc"),
            ("jenis", "3"), ("jenis", "1 OR 1=1"), ("category_id", "abc"), ("category_id", "0"),
            ("date_from", "2026-02-30"), ("date_from", "2026-1-5"), ("date_to", "0000-01-01"),
            ("date_to", "2026-01-01'; DROP TABLE users;--"), ("sort_by", "nominal; DROP TABLE users"),
            ("sort_by", "id_akuntransaksi"), ("sort_order", "sideways"), ("search", "a\0b"),
        ] {
            let message = parse(List::Transactions, &[(name, value)]).expect_err(value);
            assert!(message.starts_with(name), "{message}");
            assert!(!message.contains("DROP"), "{message}");
        }
        assert!(parse(List::Transactions, &[("search", &"é".repeat(200))]).is_ok());
        assert!(parse(List::Transactions, &[("search", &"é".repeat(201))]).is_err());
        assert!(parse(List::Transactions, &[("date_from", "2026-02-01"), ("date_to", "2026-01-31")]).is_err());
    }

    #[test]
    fn rows_are_filtered_sorted_and_totalled_like_the_mobile_client() {
        let rows = json!([
            {"id": 1, "name": "Gaji", "jenis": 1, "nominal": 1000.10, "transactionDate": "2026-10-01T00:00:00", "category": null},
            {"id": 2, "name": "Makan 100%", "jenis": 2, "nominal": 20.05, "transactionDate": "2026-10-31T23:59:59", "category": {"id": 7, "category_name": "Kuliner"}},
            {"id": 3, "name": null, "jenis": 2, "nominal": null, "transactionDate": null, "category": null},
            {"id": 4, "name": "bensin", "jenis": 2, "nominal": 3, "transactionDate": "2026-11-01T00:00:00", "category": null},
        ]);
        assert_eq!(ids(&[("date_from", "2026-10-01"), ("date_to", "2026-10-31")], &rows), [2, 1]);
        assert_eq!(ids(&[("search", "KULINER")], &rows), [2]);
        assert_eq!(ids(&[("search", "%")], &rows), [2]); // Text, not a wildcard.
        assert_eq!(ids(&[("search", "1000.1")], &rows), [1]);
        assert_eq!(ids(&[("category_id", "7")], &rows), [2]);
        assert_eq!(ids(&[("jenis", "2")], &rows), [4, 2, 3]);
        assert_eq!(ids(&[("sort_order", "asc")], &rows), [1, 2, 4, 3]); // Undated stays last.
        assert_eq!(ids(&[("sort_by", "name")], &rows), [4, 1, 2, 3]);
        assert_eq!(ids(&[("sort_by", "nominal"), ("sort_order", "desc")], &rows), [1, 2, 4, 3]);

        let page = parse(List::Transactions, &[("page", "2"), ("limit", "3")]).unwrap().unwrap()
            .apply(rows.as_array().unwrap().clone()).unwrap();
        assert_eq!(page.rows.len(), 1);
        assert_eq!(Value::Object(page.extra), json!({
            "pagination": {"page": 2, "limit": 3, "total": 4, "total_pages": 2},
            "summary": {"income": 1000.1, "expense": 23.05},
        }));
    }
}
