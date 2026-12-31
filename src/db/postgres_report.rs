//! Totals per category and period, computed in SQL so clients do not need the
//! complete transaction list. The rules follow the mobile report screen.
use super::*;
use jiff::{civil::Date, Span};

/// `r`: one row per matching transaction, without transfers between accounts. A valid category type decides the
/// direction; `valid` marks rows whose amount and `jenis` can be totalled.
pub(super) fn source<'a>(account: i64, email: &'a str, query: &'a ListQuery) -> QueryBuilder<'a, Postgres> {
    let mut sql = QueryBuilder::new("WITH t AS (SELECT tk.category_id,tk.jenis,tk.nominal,tk.transaksi_date");
    push_transaction_filter(&mut sql, account, email, query);
    sql.push(" AND tk.transfer_id IS NULL),c AS (SELECT c.id,c.category_name,CASE WHEN c.category_type IN (1,2) THEN c.category_type END AS category_type
        FROM category c JOIN akunkeuangan ak ON ak.id=c.id_akuntransaksi JOIN users u ON u.id=ak.id_user
        WHERE c.archived_at IS NULL AND ").push(OWNED).push_bind(email).push("),r AS (SELECT c.id AS category_id,c.category_name,
        COALESCE(c.category_type,CASE WHEN t.jenis IN (1,2) THEN t.jenis END)::int AS direction,
        COALESCE(c.category_type<>t.jenis,false) AS mismatched,t.nominal,
        ((t.transaksi_date AT TIME ZONE 'Asia/Jakarta') AT TIME ZONE 'UTC')::date AS day,
        COALESCE(t.jenis IN (1,2) AND t.nominal>=0 AND t.nominal<'Infinity',false) AS valid
        FROM t LEFT JOIN c ON c.id=t.category_id) ");
    sql
}

fn push_valid(sql: &mut QueryBuilder<'_, Postgres>, direction: Option<i64>) {
    sql.push(" FROM r WHERE valid");
    if let Some(direction) = direction {
        sql.push(" AND direction=").push_bind(direction);
    }
}

pub(super) fn amount(row: &PgRow, index: usize) -> Result<Value> {
    Ok(json_shape::fmt_decimal(Some(row.try_get(index)?)))
}

fn day(row: &PgRow, index: usize) -> Result<Option<Date>> {
    Ok(text(row, index)?.map(|v| v.parse()).transpose()?)
}

/// Interval name and the first day of every chart point: days up to 31 days,
/// months up to 120 months, otherwise years.
fn buckets(start: Date, end: Date) -> Result<(&'static str, Vec<Date>)> {
    let after = end.checked_add(Span::new().days(1)).unwrap_or(end);
    let months = (i32::from(after.year()) - i32::from(start.year())) * 12 + i32::from(after.month()) - i32::from(start.month());
    let (unit, first, step) = if start.until(end)?.get_days() < 31 {
        ("day", start, Span::new().days(1))
    } else if months <= 120 {
        ("month", start.first_of_month(), Span::new().months(1))
    } else {
        ("year", start.first_of_year(), Span::new().years(1))
    };
    Ok((unit, std::iter::successors(Some(first), |date| date.checked_add(step).ok()).take_while(|date| *date <= end).collect()))
}

/// Every transaction from `from` until `to`, without other filters.
pub(super) fn between(from: Date, to: Option<Date>) -> Result<ListQuery> {
    let all = ListQuery::parse_report(&Default::default()).map_err(anyhow::Error::msg)?;
    Ok(ListQuery { date_from: Some(from.to_string()), date_to: to.map(|day| day.to_string()), ..all })
}

/// Balances at the start of `start` and at the end of every chart point, and the
/// money moved in from other accounts minus the money moved out: today's balance
/// minus every later transaction. It counts by `jenis`, exactly as the account's
/// `saldo` does, and includes transfers, which income and expense leave out.
async fn balances(conn: &mut PgConnection, account: i64, email: &str, start: Date, end: Date, points: &[Date]) -> Result<(Vec<Value>, Value)> {
    let after = between(start, None)?;
    let next = end.checked_add(Span::new().days(1)).unwrap_or(end);
    // Everything from one of these days on is taken off the balance again.
    let bounds: Vec<String> = std::iter::once(start).chain(points.iter().skip(1).copied()).chain([next]).map(|day| day.to_string()).collect();
    let mut sql = QueryBuilder::new("WITH t AS (SELECT CASE tk.jenis WHEN 1 THEN tk.nominal WHEN 2 THEN -tk.nominal END AS amount,tk.transfer_id,
        ((tk.transaksi_date AT TIME ZONE 'Asia/Jakarta') AT TIME ZONE 'UTC')::date AS day");
    push_transaction_filter(&mut sql, account, email, &after);
    sql.push(format!("),d AS MATERIALIZED (SELECT day,SUM(amount) AS amount,SUM(amount) FILTER (WHERE transfer_id IS NOT NULL) AS moved FROM t GROUP BY day),
        b AS (SELECT {BALANCE} AS saldo FROM akunkeuangan WHERE akunkeuangan.id=")).push_bind(account)
        .push(" AND EXISTS(SELECT 1 FROM akunkeuangan ak JOIN users u ON u.id=ak.id_user WHERE ak.id=akunkeuangan.id AND ")
        .push(OWNED).push_bind(email).push("))
        SELECT ((SELECT saldo FROM b)-COALESCE((SELECT SUM(d.amount) FROM d WHERE d.day>=p.day::date),0))::text,
        COALESCE((SELECT SUM(d.moved) FROM d WHERE d.day<").push_bind(next.to_string()).push("::text::date),0)::text
        FROM UNNEST(").push_bind(bounds).push("::text[]) WITH ORDINALITY p(day,n) ORDER BY p.n");
    let rows = sql.build().fetch_all(conn).await?;
    let balances = rows.iter().map(|row| Ok(json_shape::fmt_decimal(row.try_get::<Option<&str>, _>(0)?))).collect::<Result<Vec<_>>>()?;
    Ok((balances, amount(&rows[0], 1)?))
}

/// What the home screen shows, in one answer: a daily series that starts three
/// whole months before the month of `date`, and the categories of the calendar
/// week (from Monday) and month that end on `date`.
pub(super) async fn overview(conn: &mut PgConnection, account: i64, email: &str, date: Date) -> Result<Value> {
    let month = date.first_of_month();
    let week = date.checked_sub(Span::new().days(i64::from(date.weekday().to_monday_zero_offset())))?;
    let first = month.checked_sub(Span::new().months(3))?;
    let range = between(first, Some(date))?;
    let mut sql = source(account, email, &range);
    sql.push("SELECT day::text,COALESCE(SUM(nominal) FILTER (WHERE direction=1),0)::text,COALESCE(SUM(nominal) FILTER (WHERE direction=2),0)::text");
    push_valid(&mut sql, None);
    sql.push(" GROUP BY day");
    let mut sums = HashMap::new();
    for row in sql.build().fetch_all(&mut *conn).await? {
        sums.insert(row.try_get::<String, _>(0)?, (amount(&row, 1)?, amount(&row, 2)?));
    }
    let daily: Vec<_> = std::iter::successors(Some(first), |day| day.tomorrow().ok()).take_while(|day| *day <= date).map(|day| {
        let (income, expense) = sums.remove(&day.to_string()).unwrap_or((json!(0), json!(0)));
        json!({"date": day.to_string(), "income": income, "expense": expense})
    }).collect();

    let mut periods = Vec::new();
    for from in [week, month] {
        let range = between(from, Some(date))?;
        let mut sql = source(account, email, &range);
        sql.push("SELECT category_id,category_name,direction,SUM(nominal)::text,COUNT(*)");
        push_valid(&mut sql, None);
        sql.push(" GROUP BY category_id,category_name,direction ORDER BY SUM(nominal) DESC,category_id NULLS LAST,direction");
        let categories = sql.build().fetch_all(&mut *conn).await?.iter().map(|row| Ok(json!({
            "category_id": row.try_get::<Option<i64>, _>(0)?,
            "category_name": text(row, 1)?,
            "category_type": row.try_get::<Option<i32>, _>(2)?,
            "amount": amount(row, 3)?,
            "count": row.try_get::<i64, _>(4)?,
        }))).collect::<Result<Vec<_>>>()?;
        periods.push(json!({"date_from": from.to_string(), "date_to": date.to_string(), "categories": categories}));
    }
    let month = periods.pop();
    Ok(json!({"date": date.to_string(), "daily": daily, "week": periods.pop(), "month": month}))
}

pub(super) async fn load(conn: &mut PgConnection, account: i64, email: &str, query: &ListQuery) -> Result<Value> {
    // `jenis` applies to the effective direction, not to the stored column.
    let direction = query.direction;
    let filter = ListQuery { direction: None, ..query.clone() };

    let mut sql = source(account, email, &filter);
    sql.push("SELECT COALESCE(SUM(nominal) FILTER (WHERE direction=1),0)::text,COALESCE(SUM(nominal) FILTER (WHERE direction=2),0)::text,
        COALESCE(SUM(CASE direction WHEN 1 THEN nominal ELSE -nominal END),0)::text,COUNT(*),COUNT(*) FILTER (WHERE mismatched),
        COUNT(*) FILTER (WHERE day IS NULL),MIN(day)::text,MAX(day)::text,(SELECT COUNT(*) FROM r WHERE NOT valid)");
    push_valid(&mut sql, direction);
    let totals = sql.build().fetch_one(&mut *conn).await?;
    let bound = |value: &Option<String>| value.as_deref().map(str::parse::<Date>).transpose();
    let start = bound(&query.date_from)?.or(day(&totals, 6)?);
    let end = bound(&query.date_to)?.or(day(&totals, 7)?);

    // Three complete calendar months before the month in which the range starts.
    let month = bound(&query.date_from)?.unwrap_or_else(|| crate::util::app_now().date()).first_of_month();
    let previous = ListQuery {
        date_from: Some(month.checked_sub(Span::new().months(3))?.to_string()),
        date_to: Some(month.checked_sub(Span::new().days(1))?.to_string()),
        ..filter.clone()
    };
    let mut sql = source(account, email, &previous);
    sql.push("SELECT GROUPING(category_id),category_id,direction,ROUND(SUM(nominal)/3,2)::text");
    push_valid(&mut sql, direction);
    sql.push(" GROUP BY GROUPING SETS ((category_id,direction),(direction))");
    let mut averages = HashMap::new();
    for row in sql.build().fetch_all(&mut *conn).await? {
        averages.insert((row.try_get::<i32, _>(0)? == 1, row.try_get::<Option<i64>, _>(1)?, row.try_get::<i32, _>(2)?), amount(&row, 3)?);
    }
    let average = |total: bool, category: Option<i64>, direction: i32| {
        averages.get(&(total, category, direction)).cloned().unwrap_or(json!(0))
    };

    let mut sql = source(account, email, &filter);
    sql.push("SELECT category_id,category_name,direction,SUM(nominal)::text,COUNT(*)");
    push_valid(&mut sql, direction);
    sql.push(" GROUP BY category_id,category_name,direction ORDER BY SUM(nominal) DESC,category_id NULLS LAST,direction");
    let categories = sql.build().fetch_all(&mut *conn).await?.iter().map(|row| {
        let (category, direction) = (row.try_get(0)?, row.try_get(2)?);
        Ok(json!({
            "category_id": category,
            "category_name": text(row, 1)?,
            "category_type": direction,
            "amount": amount(row, 3)?,
            "count": row.try_get::<i64, _>(4)?,
            "previous_three_month_average": average(false, category, direction),
        }))
    }).collect::<Result<Vec<_>>>()?;

    let (mut interval, mut points, mut days) = (Value::Null, Vec::new(), 0);
    let (mut balance, mut moved) = (Vec::new(), Value::Null);
    if let (Some(start), Some(end)) = (start, end) {
        let (unit, dates) = buckets(start, end)?;
        let mut sql = source(account, email, &filter);
        // `unit` is one of the three constants above.
        sql.push(format!("SELECT DATE_TRUNC('{unit}',day::timestamp)::date::text,COALESCE(SUM(nominal) FILTER (WHERE direction=1),0)::text,
            COALESCE(SUM(nominal) FILTER (WHERE direction=2),0)::text"));
        push_valid(&mut sql, direction);
        sql.push(" AND day IS NOT NULL GROUP BY 1");
        let mut sums = HashMap::new();
        for row in sql.build().fetch_all(&mut *conn).await? {
            sums.insert(row.try_get::<String, _>(0)?, (amount(&row, 1)?, amount(&row, 2)?));
        }
        // A balance only makes sense for all transactions of the account.
        if direction.is_none() && query.category_id.is_none() {
            (balance, moved) = balances(conn, account, email, start, end, &dates).await?;
        }
        // Periods without transactions are part of the chart.
        points = dates.iter().enumerate().map(|(index, date)| {
            let (income, expense) = sums.remove(&date.to_string()).unwrap_or((json!(0), json!(0)));
            json!({"date": date.to_string(), "income": income, "expense": expense, "balance": balance.get(index + 1)})
        }).collect();
        interval = json!(unit);
        days = start.until(end)?.get_days() + 1;
    }
    Ok(json!({
        "date_from": start.map(|v| v.to_string()),
        "date_to": end.map(|v| v.to_string()),
        "days": days,
        "count": totals.try_get::<i64, _>(3)?,
        "income": amount(&totals, 0)?,
        "expense": amount(&totals, 1)?,
        "net": amount(&totals, 2)?,
        "opening_balance": balance.first(),
        "closing_balance": balance.last(),
        "transfer_net": moved,
        "previous_three_month_average": {"income": average(true, None, 1), "expense": average(true, None, 2)},
        "categories": categories,
        "interval": interval,
        "buckets": points,
        "mismatched": totals.try_get::<i64, _>(4)?,
        "undated": totals.try_get::<i64, _>(5)?,
        "invalid": totals.try_get::<i64, _>(8)?,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chart_intervals_match_the_mobile_report() {
        for (start, end, unit, count, last) in [
            ("2026-12-01", "2026-12-31", "day", 31, "2026-12-31"),
            ("2026-02-28", "2026-02-28", "day", 1, "2026-02-28"),
            ("2026-01-15", "2026-02-15", "month", 2, "2026-02-01"),
            ("2016-01-01", "2025-12-31", "month", 120, "2025-12-01"),
            ("2016-01-01", "2026-01-31", "year", 11, "2026-01-01"),
            ("9999-12-31", "9999-12-31", "day", 1, "9999-12-31"),
        ] {
            let (actual, dates) = buckets(start.parse().unwrap(), end.parse().unwrap()).unwrap();
            assert_eq!((actual, dates.len(), dates.last().unwrap().to_string().as_str()), (unit, count, last), "{start}");
        }
    }
}
