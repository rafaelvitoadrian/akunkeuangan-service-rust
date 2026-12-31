//! Spending limits per account or category, with what was spent in the current period.
use super::*;
use super::finance::lock_child;
use super::report::{amount, between, source};
use crate::db::finance::Rejected;
use crate::models::BudgetRequest;
use jiff::{civil::Date, Span};

/// First and last day of the calendar week (from Monday) or month around `date`.
fn bounds(period: &str, date: Date) -> Result<(Date, Date)> {
    if period == "month" { return Ok((date.first_of_month(), date.last_of_month())); }
    let monday = date.checked_sub(Span::new().days(i64::from(date.weekday().to_monday_zero_offset())))?;
    Ok((monday, monday.checked_add(Span::new().days(6)).unwrap_or(Date::MAX)))
}

/// Every budget of the account. The projection extends the daily average until `date`
/// to the whole period; the recommendation divides what is left over the remaining days.
pub(super) async fn list(conn: &mut PgConnection, account: i64, email: &str, date: Date) -> Result<Vec<Value>> {
    let mut budgets = Vec::new();
    for period in ["month", "week"] {
        let (from, to) = bounds(period, date)?;
        let (days, elapsed) = (from.until(to)?.get_days() + 1, from.until(date)?.get_days() + 1);
        let left = days - elapsed + 1;
        let range = between(from, Some(to))?;
        let mut sql = source(account, email, &range);
        sql.push(",s AS (SELECT b.id,b.category_id,b.amount,c.category_name,COALESCE(SUM(r.nominal),0) AS spent,
            COALESCE(SUM(r.nominal) FILTER (WHERE r.day<=").push_bind(date.to_string()).push("::text::date),0) AS so_far
            FROM budget b JOIN akunkeuangan ak ON ak.id=b.id_akuntransaksi JOIN users u ON u.id=ak.id_user
            LEFT JOIN c ON c.id=b.category_id
            LEFT JOIN r ON r.valid AND r.direction=2 AND (b.category_id IS NULL OR r.category_id=b.category_id)
            WHERE b.archived_at IS NULL AND b.id_akuntransaksi=").push_bind(account).push(" AND b.period=").push_bind(period)
            .push(" AND ").push(OWNED).push_bind(email)
            // The three numbers are integers computed above.
            .push(format!(" GROUP BY b.id,c.category_name)
            SELECT id,category_id,category_name,amount::text,spent::text,(amount-spent)::text,ROUND(so_far/{elapsed},2)::text,
            GREATEST(spent,ROUND(so_far*{days}/{elapsed},2))::text,ROUND(GREATEST(amount-spent,0)/{left},2)::text
            FROM s ORDER BY category_id IS NOT NULL,spent/amount DESC,id"));
        for row in sql.build().fetch_all(&mut *conn).await? {
            budgets.push(json!({
                "id": row.try_get::<i64, _>(0)?,
                "category_id": row.try_get::<Option<i64>, _>(1)?,
                "category_name": text(&row, 2)?,
                "period": period,
                "date_from": from.to_string(),
                "date_to": to.to_string(),
                "days_left": left,
                "amount": amount(&row, 3)?,
                "spent": amount(&row, 4)?,
                "remaining": amount(&row, 5)?,
                "daily_average": amount(&row, 6)?,
                "projected": amount(&row, 7)?,
                "recommended_daily": amount(&row, 8)?,
            }));
        }
    }
    Ok(budgets)
}

/// The caller holds the lock on the account.
pub(super) async fn save(conn: &mut PgConnection, account: i64, req: BudgetRequest, create: bool) -> Result<Value> {
    let period = req.period.as_deref().unwrap_or("month");
    let limit = req.amount.map(|v| v.to_string()).filter(|v| positive(v)).ok_or(Rejected::Invalid)?;
    ensure!(matches!(period, "week" | "month") && create == (req.id == 0), Rejected::Invalid);
    if let Some(category) = req.category_id {
        lock_child(conn, "category", category, account).await?;
        let expense: Option<bool> = sqlx::query_scalar("SELECT category_type=2 FROM category WHERE id=$1")
            .bind(category).fetch_one(&mut *conn).await?;
        ensure!(expense == Some(true), Rejected::Invalid);
    }
    let id: i64 = if create {
        sqlx::query_scalar("INSERT INTO budget(id_akuntransaksi,category_id,period,amount) VALUES($1,$2,$3,$4::text::numeric) RETURNING id")
            .bind(account).bind(req.category_id).bind(period).bind(&limit).fetch_one(&mut *conn).await?
    } else {
        lock_child(conn, "budget", req.id, account).await?;
        sqlx::query_scalar("UPDATE budget SET category_id=$2,period=$3,amount=$4::text::numeric,updateddate=LOCALTIMESTAMP WHERE id=$1 RETURNING id")
            .bind(req.id).bind(req.category_id).bind(period).bind(&limit).fetch_one(&mut *conn).await?
    };
    audit::record(conn, audit::Kind::Budget, &[(if create { audit::CREATED } else { audit::UPDATED }, id)]).await?;
    Ok(json!({"id": id, "idAkun": account, "category_id": req.category_id, "period": period,
        "amount": json_shape::fmt_decimal(Some(&limit))}))
}

/// End these budgets, with one audit entry each.
pub(super) async fn archive(conn: &mut PgConnection, ids: Vec<i64>) -> Result<()> {
    sqlx::query("UPDATE budget SET archived_at=now() WHERE id=ANY($1)").bind(&ids).execute(&mut *conn).await?;
    let deleted: Vec<_> = ids.into_iter().map(|id| (audit::DELETED, id)).collect();
    audit::record(conn, audit::Kind::Budget, &deleted).await
}

/// JSON numbers already have at most 38 digits, so only the sign and zero matter here.
pub(super) fn positive(value: &str) -> bool {
    value.parse::<f64>().is_ok_and(|v| v > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn periods_follow_the_calendar() {
        for (period, date, from, to) in [
            ("month", "2028-02-10", "2028-02-01", "2028-02-29"),
            ("week", "2026-12-31", "2026-12-28", "2027-01-03"),
            ("week", "2026-12-28", "2026-12-28", "2027-01-03"),
            ("week", "2027-01-03", "2026-12-28", "2027-01-03"),
        ] {
            let actual = bounds(period, date.parse().unwrap()).unwrap();
            assert_eq!((actual.0.to_string().as_str(), actual.1.to_string().as_str()), (from, to), "{period} {date}");
        }
    }
}
