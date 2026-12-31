//! Writes and reads the audit trail in the Java service's format.
//!
//! Entries are written in the transaction that changes the data: a rolled back
//! change leaves no entry, and a committed change always has one.
use super::*;
use crate::audit::{EventQuery, Origin, DEFAULT_LIMIT, ORIGIN};
use crate::db::audit_gson;

pub(in crate::db) const CREATED: &str = "CREATED";
pub(in crate::db) const UPDATED: &str = "UPDATED";
pub(in crate::db) const DELETED: &str = "DELETED";

#[derive(Clone, Copy)]
pub(in crate::db) enum Kind { Account, Category, Transaction, Budget, User, Role, Profile }
impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Account => "AkunKeuangan",
            Kind::Category => "Category",
            Kind::Transaction => "TransaksiKeuangan",
            Kind::Budget => "Budget",
            Kind::User => "User",
            Kind::Role => "UserRole",
            Kind::Profile => "PermissionProfile",
        }
    }
}

/// An audited row as it is now.
#[derive(Default)]
struct Snapshot {
    identifier: String,
    data: String,
    master: Option<i64>,
    revision: Option<i64>,
}

/// Commons Lang `StringUtils.abbreviate`.
fn abbreviate(value: &str, max: usize) -> String {
    if value.chars().count() <= max { return value.to_string(); }
    value.chars().take(max - 3).chain("...".chars()).collect()
}
fn left(value: &str, max: usize) -> String { value.chars().take(max).collect() }

/// Java's reflective `toString()`, which identifies entities without a business
/// identifier. For users Java also printed the password hash and salt: never add those.
fn describe(class: &str, id: i64, fields: &[(&str, Option<String>)]) -> String {
    let fields: String = fields.iter()
        .map(|(name, value)| format!("{name}={},", value.as_deref().unwrap_or("<null>"))).collect();
    format!("{class}[{fields}ident={id}]")
}

/// Business properties as JSON. Blank values are left out and keys keep the order
/// of the `java.util.HashMap` (16 buckets) that the Java service serialized.
fn properties(mut fields: Vec<(&str, Value)>) -> String {
    fields.retain(|(_, v)| match v {
        Value::Null => false,
        Value::String(v) => !v.trim().is_empty(),
        Value::Array(v) => !v.is_empty(),
        _ => true,
    });
    fields.sort_by_key(|(name, _)| {
        let hash = name.encode_utf16().fold(0u32, |h, c| h.wrapping_mul(31).wrapping_add(c.into()));
        (hash ^ (hash >> 16)) & 15
    });
    Value::Object(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect()).to_string()
}

fn user_identifier(row: &PgRow) -> Result<String> {
    Ok(describe("UserPO", row.try_get(0)?, &[("name", text(row, 1)?), ("email", text(row, 2)?), ("username", text(row, 3)?)]))
}
const USER_SNAPSHOT: &str = "SELECT id,name,email,username,ident_master,ident_revision,
    (SELECT count(*) FROM useraccountpermissionprofile WHERE user_id=users.id) FROM users";
fn user_snapshot(row: &PgRow) -> Result<Snapshot> {
    let identifier = user_identifier(row)?;
    let profile = json!({"UserAccount": format!("User({identifier})"),
        "PermissionProfile": "PermissionProfile(AKN/PERMISSION)"});
    let profiles: i64 = row.try_get(6)?;
    Ok(Snapshot {
        data: properties(vec![("Name", json!(text(row, 1)?)), ("Email", json!(text(row, 2)?)),
            ("Username", json!(text(row, 3)?)),
            ("UserAccountPermissionProfileSet", (0..profiles).map(|_| profile.clone()).collect())]),
        identifier,
        master: row.try_get(4)?,
        revision: row.try_get(5)?,
    })
}

async fn snapshot(conn: &mut PgConnection, kind: Kind, id: i64) -> Result<Snapshot> {
    Ok(match kind {
        Kind::Account => {
            let row = sqlx::query("SELECT name,description,id_user::text,account_number,ident_master,ident_revision FROM akunkeuangan WHERE id=$1")
                .bind(id).fetch_one(&mut *conn).await?;
            let master: Option<i64> = row.try_get(4)?;
            // Revisions have no transactions of their own; use the balance users see.
            let balance = sqlx::query(&format!("SELECT {AKUN_COLS} FROM AKUNKEUANGAN WHERE ID=$1"))
                .bind(master.unwrap_or(id)).fetch_one(&mut *conn).await?;
            let (name, description, saldo, number) =
                (text(&row, 0)?, text(&row, 1)?, text(&balance, 4)?, text(&row, 3)?);
            Snapshot {
                data: properties(vec![("name", json!(name)), ("description", json!(description)),
                    ("saldo", json!(saldo)), ("accountNumber", json!(number))]),
                identifier: describe("AkunKeuanganPO", id, &[("name", name), ("description", description),
                    ("idUser", text(&row, 2)?), ("saldo", saldo), ("accountNumber", number)]),
                master,
                revision: row.try_get(5)?,
            }
        }
        Kind::Category => {
            let row = sqlx::query("SELECT category_name,category_type::text,id_akuntransaksi::text FROM category WHERE id=$1")
                .bind(id).fetch_one(conn).await?;
            let (name, direction) = (text(&row, 0)?, text(&row, 1)?);
            Snapshot {
                data: properties(vec![("category_name", json!(name)), ("category_type", json!(direction))]),
                identifier: describe("CategoryPO", id, &[("category_name", name), ("category_type", direction),
                    ("akunKeuangan", text(&row, 2)?)]),
                ..Default::default()
            }
        }
        Kind::Transaction => {
            let row = sqlx::query("SELECT name,description,jenis::text,nominal::text,
                to_char(transaksi_date,'YYYY-MM-DD HH24:MI:SS.US'),id_akuntransaksi::text,category_id::text,internalreference
                FROM transaksikeuangan WHERE id=$1").bind(id).fetch_one(conn).await?;
            let (name, description, direction, amount) =
                (text(&row, 0)?, text(&row, 1)?, text(&row, 2)?, text(&row, 3)?);
            // java.sql.Timestamp.toString keeps at least one fraction digit.
            let date = text(&row, 4)?.map(|v| {
                let v = v.trim_end_matches('0');
                if v.ends_with('.') { format!("{v}0") } else { v.to_string() }
            });
            Snapshot {
                data: properties(vec![("name", json!(name)), ("description", json!(description)),
                    ("jenis", json!(direction)), ("nominal", json!(amount)), ("transactionDate", json!(date))]),
                identifier: describe("TransaksiKeuanganPO", id, &[("name", name), ("description", description),
                    ("idAkunKeuangan", text(&row, 5)?), ("category", text(&row, 6)?), ("jenis", direction),
                    ("nominal", amount), ("transactionDate", date), ("internalreference", text(&row, 7)?)]),
                ..Default::default()
            }
        }
        Kind::Budget => {
            let row = sqlx::query("SELECT period,amount::text,id_akuntransaksi::text,category_id::text FROM budget WHERE id=$1")
                .bind(id).fetch_one(conn).await?;
            let (period, amount, category) = (text(&row, 0)?, text(&row, 1)?, text(&row, 3)?);
            Snapshot {
                data: properties(vec![("period", json!(period)), ("amount", json!(amount)), ("category", json!(category))]),
                identifier: describe("Budget", id, &[("period", period), ("amount", amount),
                    ("idAkunKeuangan", text(&row, 2)?), ("category", category)]),
                ..Default::default()
            }
        }
        Kind::User => user_snapshot(&sqlx::query(&format!("{USER_SNAPSHOT} WHERE id=$1")).bind(id).fetch_one(conn).await?)?,
        Kind::Role => {
            let row = sqlx::query("SELECT name,shortname,description,to_char(last_update,'YYYY-MM-DD HH24:MI:SS.US'),
                activation_status,internal::text,applicable_for_poa::text,last_update_user::text FROM userrole WHERE id=$1")
                .bind(id).fetch_one(&mut *conn).await?;
            let functions = sqlx::query("SELECT f.function_name,a.name FROM userrolefunction rf
                JOIN security_function f ON f.id=rf.function_id JOIN accesslevel a ON a.id=rf.accesslevel_id
                WHERE rf.role_id=$1 ORDER BY 1").bind(id).fetch_all(conn).await?.iter()
                .map(|row| Ok(json!({"Function": format!("Function({})", row.try_get::<String,_>(0)?),
                    "AccessLevel": format!("AccessLevel({})", row.try_get::<String,_>(1)?)})))
                .collect::<Result<Vec<_>>>()?;
            Snapshot {
                data: properties(vec![("Name", json!(text(&row, 0)?)), ("Shortname", json!(text(&row, 1)?)),
                    ("Description", json!(text(&row, 2)?)),
                    ("LastUpdate", json!(text(&row, 3)?.map(|v| v.replace(' ', "T") + &audit_gson::offset()))),
                    ("ActivationStatus", json!(text(&row, 4)?)), ("Functions", json!(functions)),
                    ("Internal", json!(text(&row, 5)?)), ("ApplicableForPOA", json!(text(&row, 6)?)),
                    ("IdentUserAccount", json!(text(&row, 7)?))]),
                identifier: text(&row, 1)?.unwrap_or_default(),
                ..Default::default()
            }
        }
        Kind::Profile => {
            let row = sqlx::query("SELECT name,user_id,deactivation_date::text FROM permissionprofile WHERE id=$1")
                .bind(id).fetch_one(&mut *conn).await?;
            let roles: Vec<String> = sqlx::query_scalar("SELECT 'UserRole('||r.shortname||')' FROM permissionprofile_userrole pr
                JOIN userrole r ON r.id=pr.role_id WHERE pr.profile_id=$1 ORDER BY r.shortname COLLATE \"C\"")
                .bind(id).fetch_all(&mut *conn).await?;
            let owner = match row.try_get::<Option<i64>, _>(1)? {
                Some(user) => Some(format!("User({})", user_identifier(&sqlx::query("SELECT id,name,email,username FROM users WHERE id=$1")
                    .bind(user).fetch_one(conn).await?)?)),
                None => None,
            };
            Snapshot {
                data: properties(vec![("Name", json!(text(&row, 0)?)), ("UserRoleSet", json!(roles)),
                    ("UserAccount", json!(owner)), ("DeactivationDate", json!(text(&row, 2)?))]),
                identifier: "AKN/PERMISSION".into(),
                ..Default::default()
            }
        }
    })
}

/// Record one entry per changed row. Call after the change, or before a hard delete.
pub(in crate::db) async fn record(conn: &mut PgConnection, kind: Kind, changes: &[(&'static str, i64)]) -> Result<()> {
    if changes.is_empty() { return Ok(()); }
    // Bootstrap and operator commands run outside a request.
    let origin = ORIGIN.try_with(Origin::clone).ok();
    let kind_of_event = if origin.is_some() { "WEB_REQUEST" } else { "SYSTEM_EVENT" };
    let origin = origin.unwrap_or_else(|| Origin {
        id: uuid::Uuid::new_v4().to_string(), path: "SYSTEM".into(), actor: None, remote_host: None,
    });
    for (action, id) in changes {
        let mut row = snapshot(conn, kind, *id).await?;
        if *action == DELETED { row.data = DELETED.into(); }
        write(conn, &origin, kind_of_event, origin.actor.as_deref(), (action, kind, *id, row)).await?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Session { Login, Refused, Logout }

/// Record a login attempt or logout. An address that matches no account is not
/// stored: people sometimes type their password in the email field.
pub(super) async fn record_session(conn: &mut PgConnection, email: &str, session: Session) -> Result<()> {
    let Ok(origin) = ORIGIN.try_with(Origin::clone) else { return Ok(()) };
    let found = sqlx::query(&format!("{USER_SNAPSHOT} WHERE email=$1 AND ident_master IS NULL ORDER BY id LIMIT 1"))
        .bind(email).fetch_optional(&mut *conn).await?;
    let user: Option<i64> = found.as_ref().map(|row| row.try_get(0)).transpose()?;
    let mut row = found.as_ref().map(user_snapshot).transpose()?.unwrap_or_default();
    row.data = match (session, user) {
        (Session::Login, _) => "Login succeeded",
        (Session::Refused, Some(_)) => "Login failed",
        (Session::Refused, None) => "Login failed: unknown account",
        (Session::Logout, _) => "Logout",
    }.into();
    let action = if session == Session::Refused { "ERROR" } else { "RESULT" };
    write(conn, &origin, "WEB_REQUEST", user.map(|_| email), (action, Kind::User, user.unwrap_or(0), row)).await
}

/// Write one entry, and its event unless an earlier entry of the request did.
async fn write(conn: &mut PgConnection, origin: &Origin, event_type: &str, email: Option<&str>,
    (action, kind, id, row): (&str, Kind, i64, Snapshot)) -> Result<()> {
    let now = crate::util::app_now();
    let user = email.map(|email| abbreviate(&format!("AKN/{}", email.to_uppercase()), 120));
    // Same threshold as Java, which counts UTF-16 units.
    let compressed = if row.data.encode_utf16().count() > 90 { Some(audit_gson::deflate(row.data.as_bytes())?) } else { None };
    // A request can change data in more than one transaction but has one event.
    sqlx::query("WITH event AS (
            INSERT INTO auditevent(eventid,eventname,eventtype,username,participantmainid,eventtimestamp,nanosecondsontimestamp,remotehost)
            SELECT $1,$2,$3,$4,$4,$5::text::timestamp,$6,$7 WHERE NOT EXISTS(SELECT FROM auditevent WHERE eventid=$1))
        INSERT INTO auditevententry(eventid,entryname,entrytimestamp,nanosecondsontimestamp,businessidentifier,
        entrydata,compressedentrydata,entityname,entityid,masterid,revisionid)
        VALUES($1,$8,$5::text::timestamp,$6,$9,$10,$11,$12,$13,$14,$15)")
        .bind(&origin.id).bind(abbreviate(&origin.path, 250)).bind(event_type).bind(user)
        .bind(sql_time(now)).bind(now.subsec_nanosecond())
        .bind(origin.remote_host.as_deref().map(|v| abbreviate(v, 45)))
        .bind(action).bind(left(&row.identifier, 512)).bind(compressed.is_none().then_some(row.data)).bind(compressed)
        .bind(kind.name()).bind(id).bind(row.master).bind(row.revision)
        .execute(conn).await?;
    Ok(())
}
fn sql_time(time: jiff::civil::DateTime) -> String { time.strftime("%Y-%m-%d %H:%M:%S%.6f").to_string() }

pub(super) async fn events(conn: &mut PgConnection, query: &EventQuery) -> Result<Vec<Value>> {
    let mut sql = QueryBuilder::<Postgres>::new("SELECT DISTINCT ae.eventid,ae.eventname,ae.eventtype,ae.parentid,ae.username,
        ae.participantmainid,to_char(ae.eventtimestamp,'YYYY-MM-DD HH24:MI:SS'),ae.nanosecondsontimestamp,ae.remotehost,ae.eventtimestamp
        FROM auditevent ae");
    if !query.entry_names.is_empty() || query.entity_type.is_some() || query.business_id.is_some() {
        sql.push(" JOIN auditevententry entry ON entry.eventid=ae.eventid");
    }
    sql.push(" WHERE TRUE");
    // Column names are constants; every value from the request is bound.
    for (column, value) in [("ae.eventid", &query.event_id), ("ae.eventname", &query.event_name),
        ("ae.username", &query.user_id), ("ae.participantmainid", &query.participant),
        ("entry.businessidentifier", &query.business_id), ("entry.entityname", &query.entity_type)] {
        if let Some(value) = value {
            sql.push(format!(" AND lower({column}) LIKE lower(")).push_bind(format!("%{value}%")).push(")");
        }
    }
    for (column, values) in [("ae.eventtype", &query.event_types), ("entry.entryname", &query.entry_names)] {
        if !values.is_empty() {
            sql.push(format!(" AND {column}=ANY(")).push_bind(values).push(")");
        }
    }
    for (operator, time) in [(">=", query.from), ("<=", query.to)] {
        if time.is_some() {
            sql.push(format!(" AND ae.eventtimestamp{operator}")).push_bind(timestamp_to_sql(time)).push("::text::timestamp");
        }
    }
    sql.push(" ORDER BY ae.eventtimestamp DESC,ae.nanosecondsontimestamp DESC,ae.eventid LIMIT ").push_bind(query.limit);
    sql.build().fetch_all(conn).await?.iter().map(|row| Ok(audit_gson::event_json(
        text(row, 0)?, text(row, 1)?, text(row, 2)?, text(row, 3)?, text(row, 4)?, text(row, 5)?,
        text(row, 6)?, row.try_get(7)?, text(row, 8)?))).collect()
}

/// Newest first, at most `DEFAULT_LIMIT`, as in the Java service.
pub(super) async fn entries(conn: &mut PgConnection, event_id: &str) -> Result<Vec<Value>> {
    sqlx::query("SELECT IDENT_AUDITEVENTENTRY,ENTRYNAME,TO_CHAR(ENTRYTIMESTAMP,'YYYY-MM-DD HH24:MI:SS'),NANOSECONDSONTIMESTAMP,
        BUSINESSIDENTIFIER,ENTRYDATA,COMPRESSEDENTRYDATA,ENTITYNAME,ENTITYID,MASTERID,REVISIONID FROM AUDITEVENTENTRY
        WHERE EVENTID=$1 ORDER BY ENTRYTIMESTAMP DESC,NANOSECONDSONTIMESTAMP DESC,IDENT_AUDITEVENTENTRY DESC LIMIT $2")
        .bind(event_id).bind(DEFAULT_LIMIT).fetch_all(conn).await?.iter()
        .map(|row| audit_gson::entry_json(row.try_get(0)?, event_id, text(row, 1)?, text(row, 2)?, row.try_get(3)?,
            text(row, 4)?, text(row, 5)?, row.try_get(6)?, text(row, 7)?, row.try_get(8)?, row.try_get(9)?, row.try_get(10)?))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_keeps_java_order_and_omits_blank_values() {
        assert_eq!(properties(vec![("Name", json!("a")), ("Email", json!(" ")), ("Username", Value::Null)]), r#"{"Name":"a"}"#);
        // "b" hashes to bucket 2 and "q" to bucket 1.
        assert_eq!(properties(vec![("b", json!("1")), ("q", json!("2"))]), r#"{"q":"2","b":"1"}"#);
        assert_eq!(abbreviate("abcdef", 5), "ab...");
        assert_eq!(describe("X", 3, &[("a", None)]), "X[a=<null>,ident=3]");
    }
}
