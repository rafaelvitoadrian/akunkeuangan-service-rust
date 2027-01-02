//! Native Rust PostgreSQL repository. SQL migrations are embedded in the binary
//! and run before the listener starts; Oracle never uses this migration path.
use super::json_shape::{self, Lifecycle};
use super::postgres_lifecycle::{self as lc_sql, Fields};
use super::Repository;
use super::finance::{Change, Rejected};
use super::list_query::{self, ListQuery};
#[path = "postgres_finance.rs"]
mod finance;
#[path = "postgres_budget.rs"]
mod budget;
#[path = "postgres_report.rs"]
mod report;
#[path = "postgres_role.rs"]
mod role;
#[path = "postgres_audit.rs"]
pub(super) mod audit;
use crate::models::*;
use anyhow::{anyhow, ensure, Context, Result};
use serde_json::{json, Value};
use sqlx::postgres::{PgConnectOptions, PgPoolOptions, PgRow, PgSslMode};
use sqlx::{Connection, ConnectOptions, PgConnection, PgPool, Postgres, QueryBuilder, Row};
use std::{collections::{HashMap, HashSet}, future::Future, pin::Pin, str::FromStr, time::Duration};

type BoxFut<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;
static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("./migrations/postgres");

/// Same bound as the pool acquire timeout: a stuck statement must not hold a
/// connection forever.
/// Idle time after which a pooled connection is checked before use.
const IDLE_CHECK: Duration = Duration::from_secs(5);
const STATEMENT_TIMEOUT: &str = "SET statement_timeout='30s'";

pub struct PostgresRepo {
    pub(super) pool: PgPool,
}

impl PostgresRepo {
    // Read the generation and hash together. A concurrent password change
    // invalidates this login's generation even if verification finishes later.
    async fn check_password(&self, email: &str, password: &str, v2: bool) -> Result<Option<String>> {
        let rows = sqlx::query("SELECT pwd,password,salt,session_version::text,id FROM users WHERE email=$1
            AND ident_master IS NULL AND ident_activationtype=1 AND ident_revisionstate=1 LIMIT 2")
            .bind(email).fetch_all(&self.pool).await?;
        let [row] = rows.as_slice() else {
            super::password::verify_absent(password).await?;
            return Ok(None);
        };
        let version: String = row.try_get(3)?;
        let pwd = text(row,0)?;
        if let Some(encoded) = pwd.as_ref().filter(|v| v.starts_with("$argon2id$")) {
            return Ok(super::password::verify(password, encoded.clone()).await?.then_some(version));
        }
        let valid = if v2 {
            match (pwd, text(row,2)?) {
                (Some(hash),Some(salt)) => crate::auth::hash_password_sha256(&salt,password)==hash,
                _ => false,
            }
        } else {
            text(row,1)?.is_some_and(|hash| crate::auth::authenticate_user_sha1(password,&hash))
        };
        if !valid || password.is_empty() {
            super::password::verify_absent(password).await?;
            return Ok(None);
        }
        let id: i64 = row.try_get(4)?;
        let encoded = super::password::encode(password).await?;
        let mut tx = self.pool.begin().await?;
        let updated = sqlx::query_scalar::<_,String>("UPDATE users SET pwd=$1,password=NULL,salt=NULL
            WHERE id=$2 AND session_version::text=$3 AND ident_master IS NULL AND email=$4
            RETURNING session_version::text")
            .bind(&encoded).bind(id).bind(&version).bind(email).fetch_optional(&mut *tx).await?;
        if updated.is_some() {
            sqlx::query("UPDATE users SET pwd=$1,password=NULL,salt=NULL WHERE ident_master=$2
                AND id=(SELECT ident_revision FROM users WHERE id=$2) AND revision_effective_from IS NOT NULL")
                .bind(encoded).bind(id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(updated)
    }

    /// The `migrate` command: prepare the schema with the owner's credentials, then
    /// the restricted role the service itself connects with.
    pub async fn migrate_from_env() -> Result<()> {
        let repo = Self::open_from_env().await?;
        let setting = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let Some(role) = setting("POSTGRES_APP_USER") else { return Ok(()) };
        let password = setting("POSTGRES_APP_PASSWORD").context("POSTGRES_APP_USER requires POSTGRES_APP_PASSWORD")?;
        ensure!(setting("DATABASE_PASSWORD").as_ref() != Some(&password),
            "POSTGRES_APP_PASSWORD must differ from the migration user's password");
        repo.provision_runtime_role(&role, &password).await?;
        tracing::info!(role, "restricted PostgreSQL role ready");
        Ok(())
    }

    pub async fn from_env() -> Result<Self> {
        let repo = Self::open_from_env().await?;
        repo.bootstrap_from_env().await?;
        Ok(repo)
    }

    async fn open_from_env() -> Result<Self> {
        let (options, migrate) = Self::database_settings()?;
        Self::connect_with_options(options, migrate).await
    }

    /// One source of truth for TLS settings, credentials and migration policy.
    pub fn database_settings() -> Result<(PgConnectOptions, bool)> {
        let native_url = std::env::var("DATABASE_URL")
            .ok()
            .filter(|v| !v.trim().is_empty());
        let url = native_url
            .clone()
            .or_else(|| std::env::var("SPRING_DATASOURCE_JDBC_URL").ok())
            .context(
                "PostgreSQL requires DATABASE_URL (postgres://user:password@host:5432/database)",
            )?;
        let url = url.strip_prefix("jdbc:").unwrap_or(&url);
        ensure!(
            url.starts_with("postgres://") || url.starts_with("postgresql://"),
            "PostgreSQL requires a postgres:// or postgresql:// URL"
        );
        let mut options = PgConnectOptions::from_str(url).context("invalid PostgreSQL URL")?;
        if native_url.is_none() {
            if let Ok(user) = std::env::var("SPRING_DATASOURCE_USERNAME") {
                options = options.username(&user);
            }
            if let Ok(password) = std::env::var("SPRING_DATASOURCE_PASSWORD") {
                options = options.password(&password);
            }
        }
        // Optional separate password avoids URL encoding secrets in Compose.
        if let Ok(password) = std::env::var("DATABASE_PASSWORD") {
            options = options.password(&password);
        }
        let migrate = match std::env::var("POSTGRES_AUTO_MIGRATE").as_deref() {
            Err(_) | Ok("true") => true,
            Ok("false") => false,
            _ => return Err(anyhow!("POSTGRES_AUTO_MIGRATE must be true or false")),
        };
        check_tls(&options, std::env::var("DATABASE_REQUIRE_TLS").ok().as_deref())?;
        Ok((options.disable_statement_logging(), migrate))
    }

    async fn bootstrap_from_env(&self) -> Result<()> {
        let repo = self;
        if let Ok(seed) = std::env::var("POSTGRES_BOOTSTRAP_USER") {
            if !seed.is_empty() {
                let (email, password) = seed
                    .split_once('|')
                    .context("POSTGRES_BOOTSTRAP_USER must be email|password")?;
                ensure!(
                    !email.trim().is_empty() && !password.is_empty(),
                    "bootstrap email and password must not be empty"
                );
                // Only a new account is checked: a leftover variable must not stop a restart.
                ensure!(
                    !crate::auth::password_too_short(password) || repo.user_exists(email).await?,
                    "bootstrap password must have at least {} characters", crate::auth::MIN_PASSWORD_CHARS
                );
                if repo.bootstrap_user(email, password).await? {
                    tracing::info!("PostgreSQL bootstrap user created");
                }
                tracing::warn!("POSTGRES_BOOTSTRAP_USER is set; remove it after the first login");
            }
        }
        if let Ok(email)=std::env::var("POSTGRES_BOOTSTRAP_ADMIN_EMAIL") {
            if !email.trim().is_empty() {
                tracing::warn!("POSTGRES_BOOTSTRAP_ADMIN_EMAIL is set; remove it after provisioning");
                if !repo.provision_security_admin(&email).await? {
                    tracing::info!("administrator rights were granted at an earlier start and are not granted again");
                    return Ok(());
                }
                // An inactive user, role or profile keeps the grant without effect.
                if repo.require_function(&email, "UserAccount", 4).await.is_err() {
                    tracing::warn!("administrator assignment has no effect: the user, role or profile is inactive");
                } else {
                    tracing::info!("explicit PostgreSQL security administrator assignment ready");
                }
            }
        }
        Ok(())
    }

    pub async fn connect(url: &str, auto_migrate: bool) -> Result<Self> {
        Self::connect_with_options(PgConnectOptions::from_str(url)?, auto_migrate).await
    }

    pub async fn connect_with_options(
        options: PgConnectOptions,
        auto_migrate: bool,
    ) -> Result<Self> {
        let pool = PgPoolOptions::new()
            // Warm connections keep their prepared statements.
            .min_connections(3)
            .max_connections(15)
            .acquire_timeout(Duration::from_secs(30))
            // The pool pings a connection when it is returned. Repeating that before
            // every query doubles the wait on a distant database, so only connections
            // that have been idle for a while are checked again.
            .test_before_acquire(false)
            .before_acquire(|conn, meta| {
                Box::pin(async move {
                    if meta.idle_for >= IDLE_CHECK { sqlx::Connection::ping(conn).await?; }
                    Ok(true)
                })
            })
            .after_connect(|conn, _| {
                Box::pin(async move {
                    sqlx::query("SET TIME ZONE 'UTC'").execute(&mut *conn).await?;
                    sqlx::query(STATEMENT_TIMEOUT).execute(conn).await?;
                    Ok(())
                })
            })
            // Do not log credentials, SQL binds or request payloads.
            .connect_with(
                options
                    .application_name("akunkeuangan-rs")
                    .disable_statement_logging(),
            )
            .await
            .context("connecting PostgreSQL repository")?;
        if auto_migrate {
            tracing::info!("checking PostgreSQL schema migrations");
            // A migration may legitimately run longer than a request.
            let mut conn = pool.acquire().await?;
            sqlx::query("SET statement_timeout=0").execute(&mut *conn).await?;
            MIGRATOR.run(&mut *conn).await.context(
                "applying PostgreSQL migrations; server will not start with a failed migration",
            )?;
            enforce_unique_email(&mut conn).await?;
            sqlx::query(STATEMENT_TIMEOUT).execute(&mut *conn).await?;
            tracing::info!("PostgreSQL schema migrations ready");
        }
        // Also reject a missing/incompatible schema when migrations are disabled.
        // CREATE TABLE IF NOT EXISTS never repairs an incompatible existing table.
        for (table, cols) in [
            ("USERS", format!("{USER_COLS},{LC_COLS},session_version")),
            ("AKUNKEUANGAN", format!("{AKUN_COLS},{LC_COLS}")),
            ("CATEGORY", format!("{CATEGORY_COLS},ID_AKUNTRANSAKSI,archived_at")),
            ("TRANSAKSIKEUANGAN", format!("{TK_COLS},CATEGORY_ID,archived_at,transfer_id")),
            ("BUDGET", "ID,ID_AKUNTRANSAKSI,CATEGORY_ID,PERIOD,AMOUNT,CREATEDDATE,UPDATEDDATE,ARCHIVED_AT".into()),
            ("SYSTEMPROP", "PROPNAME,PROPVALUE".into()),
            ("USERROLE", "ID,SHORTNAME,NAME,ACTIVATION_STATUS,INTERNAL".into()),
            ("PERMISSIONPROFILE", "ID,NAME,USER_ID,DEACTIVATION_DATE".into()),
            ("USERACCOUNTPERMISSIONPROFILE", "USER_ID,PROFILE_ID".into()),
            ("PERMISSIONPROFILE_USERROLE", "PROFILE_ID,ROLE_ID".into()),
            ("USERROLEFUNCTION", "ID,ROLE_ID,FUNCTION_ID,ACCESSLEVEL_ID".into()),
            ("SECURITY_FUNCTION", "ID,FUNCTION_NAME,AUTHLEVEL_ID,DESCRIPTION".into()),
            ("ACCESSLEVEL", "ID,NAME".into()),
            ("AUTHLEVEL", "ID,NAME".into()),
            ("AUDITEVENT", "EVENTID,EVENTNAME,EVENTTYPE,PARENTID,USERNAME,PARTICIPANTMAINID,EVENTTIMESTAMP,NANOSECONDSONTIMESTAMP,REMOTEHOST".into()),
            ("AUDITEVENTENTRY", "IDENT_AUDITEVENTENTRY,EVENTID,ENTRYNAME,ENTRYTIMESTAMP,NANOSECONDSONTIMESTAMP,BUSINESSIDENTIFIER,ENTRYDATA,COMPRESSEDENTRYDATA,ENTITYNAME,ENTITYID,MASTERID,REVISIONID".into()),
        ] {
            sqlx::query(&format!("SELECT {cols} FROM {table} LIMIT 0"))
                .execute(&pool)
                .await
                .with_context(|| {
                    format!("incompatible PostgreSQL table {table}; check migrations")
                })?;
        }
        crate::util::telemetry::observe_pool(&pool);
        Ok(Self { pool })
    }

    async fn user_exists(&self, email: &str) -> Result<bool> {
        Ok(sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM USERS WHERE EMAIL=$1)")
            .bind(email).fetch_one(&self.pool).await?)
    }

    /// Explicit first-user bootstrap. Repeated startup never changes credentials.
    pub async fn bootstrap_user(&self, email: &str, password: &str) -> Result<bool> {
        ensure!(
            !email.trim().is_empty() && !password.is_empty(),
            "bootstrap email and password must not be empty"
        );
        let mut tx = self.pool.begin().await?;
        sqlx::query("SELECT pg_advisory_xact_lock(724891345012::bigint)")
            .execute(&mut *tx)
            .await?;
        let exists: bool = sqlx::query_scalar(
            // Revisions count too: a renamed first admin must not be created again.
            "SELECT EXISTS(SELECT 1 FROM USERS WHERE EMAIL=$1)",
        )
        .bind(email)
        .fetch_one(&mut *tx)
        .await?;
        if exists {
            tx.commit().await?;
            return Ok(false);
        }
        let request = UsersRequest {
            name: Some("Admin".into()),
            email: Some(email.into()),
            username: Some(email.into()),
            password: Some(password.into()),
            lifecycle_entity: Some(json!({"activationType":{"identActivationType":1}})),
            ..Default::default()
        };
        let encoded = encode_password(&request).await?;
        let user=save_user(&mut tx, request, encoded, true).await?;
        super::postgres_security::grant_admin(&mut tx,user["id"].as_i64().context("bootstrap user id")?).await?;
        tx.commit().await?;
        Ok(true)
    }
}

/// Login needs exactly one master row per email. Not a migration: imported data may
/// hold duplicates, and those must be resolved by hand without stopping the service.
async fn enforce_unique_email(conn: &mut PgConnection) -> Result<()> {
    let mut tx = conn.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock(724891345014::bigint)").execute(&mut *tx).await?;
    let duplicates: i64 = sqlx::query_scalar("SELECT count(*) FROM (SELECT FROM users
        WHERE ident_master IS NULL AND email IS NOT NULL GROUP BY email HAVING count(*)>1) d").fetch_one(&mut *tx).await?;
    if duplicates > 0 {
        tracing::warn!(duplicates, "several master users share an email and cannot log in; uniqueness is enforced at the first start after they are resolved");
    } else {
        sqlx::query("CREATE UNIQUE INDEX IF NOT EXISTS users_master_email_key ON users(email) WHERE ident_master IS NULL")
            .execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}

/// The SQLx default (`prefer`) silently falls back to plaintext. Report it, or
/// refuse to start with DATABASE_REQUIRE_TLS=true. Returns whether TLS is enforced.
fn check_tls(options: &PgConnectOptions, required: Option<&str>) -> Result<bool> {
    let required = match required {
        None | Some("" | "false") => false,
        Some("true") => true,
        _ => return Err(anyhow!("DATABASE_REQUIRE_TLS must be true or false")),
    };
    let enforced = matches!(options.get_ssl_mode(),
        PgSslMode::Require | PgSslMode::VerifyCa | PgSslMode::VerifyFull);
    ensure!(enforced || !required,
        "DATABASE_REQUIRE_TLS=true needs sslmode=require, verify-ca or verify-full in DATABASE_URL");
    if !enforced {
        tracing::warn!("PostgreSQL TLS is not enforced; set sslmode=require or stricter outside a private network");
    }
    Ok(enforced)
}

// PostgreSQL timestamps retain the legacy wall-clock storage convention. The
// HTTP serializer remains json_shape, shared with Oracle. Monetary columns are
// read as TEXT so their precision is independent of any Rust floating type.
const LC_COLS: &str = "IDENT_MASTER,IDENT_REVISION,\
    TO_CHAR(REVISION_EFFECTIVE_FROM,'YYYY-MM-DD HH24:MI:SS.US'),\
    TO_CHAR(REVISION_EFFECTIVE_TO,'YYYY-MM-DD HH24:MI:SS.US'),\
    TO_CHAR(REQUESTED_ACTIVATION_DATE,'YYYY-MM-DD'),IDENT_ACTIVATIONTYPE,IDENT_LASTUPDATEUSER,\
    TO_CHAR(LASTUPDATETIME,'YYYY-MM-DD HH24:MI:SS.US'),IDENT_REVISIONSTATE";
macro_rules! utc_ts {
    ($col:literal, $fmt:literal) => {
        concat!(
            "TO_CHAR((",
            $col,
            " AT TIME ZONE 'Asia/Jakarta') AT TIME ZONE 'UTC','",
            $fmt,
            "')"
        )
    };
}
const USER_COLS: &str = concat!(
    "ID,NAME,EMAIL,USERNAME,PWD,PASSWORD,SALT,",
    utc_ts!("CREATEDDATE", "YYYY-MM-DD HH24:MI:SS"),
    ",",
    utc_ts!("UPDATEDDATE", "YYYY-MM-DD HH24:MI:SS")
);
/// The stored SALDO only covers transactions settled by the legacy engine, which
/// does not run here. Active transactions it never settled are added on read, so
/// the balance always agrees with the transaction list. Query without an alias.
macro_rules! balance { () => {
    "(SELECT COALESCE(AKUNKEUANGAN.SALDO+SUM(v.amount),AKUNKEUANGAN.SALDO,SUM(v.amount)) FROM (\
        SELECT CASE tk.JENIS WHEN 1 THEN tk.NOMINAL WHEN 2 THEN -tk.NOMINAL END AS amount FROM TRANSAKSIKEUANGAN tk \
        WHERE tk.ID_AKUNTRANSAKSI=AKUNKEUANGAN.ID AND tk.archived_at IS NULL AND NOT EXISTS(\
            SELECT 1 FROM CSV_SETTLEMENTINSTRUCTION_AKUNKEUANGAN s WHERE s.INSTRUCTIONREFERENCE=tk.INTERNALREFERENCE)) v)"
} }
const BALANCE: &str = balance!();
const AKUN_COLS: &str = concat!(
    "ID,NAME,DESCRIPTION,ID_USER,",
    balance!(),
    "::text,",
    "ACCOUNT_NUMBER,",
    utc_ts!("CREATEDDATE", "YYYY-MM-DD HH24:MI:SS"),
    ",",
    utc_ts!("UPDATEDDATE", "YYYY-MM-DD HH24:MI:SS")
);
const CATEGORY_COLS: &str = concat!(
    "ID,CATEGORY_NAME,CATEGORY_TYPE::text,",
    utc_ts!("CREATEDDATE", "YYYY-MM-DD HH24:MI:SS.US"),
    ",",
    utc_ts!("UPDATEDDATE", "YYYY-MM-DD HH24:MI:SS.US")
);
const TK_COLS: &str = concat!(
    "ID,NAME,DESCRIPTION,ID_AKUNTRANSAKSI,JENIS::text,NOMINAL::text,",
    utc_ts!("CREATEDDATE", "YYYY-MM-DD HH24:MI:SS"),
    ",",
    utc_ts!("UPDATEDDATE", "YYYY-MM-DD HH24:MI:SS"),
    ",",
    utc_ts!("TRANSAKSI_DATE", "YYYY-MM-DD HH24:MI:SS"),
    ",EXTERNALREFERENCE,INTERNALREFERENCE"
);

/// The transfer a transaction belongs to, with its other account. Requires the alias `tk`.
const TRANSFER_COL: &str = "CASE WHEN tk.transfer_id IS NOT NULL THEN (SELECT json_build_object('id',tk.transfer_id,
    'account',json_build_object('id',a.id,'name',a.name))::text FROM transaksikeuangan o JOIN akunkeuangan a ON a.id=o.id_akuntransaksi
    WHERE o.transfer_id=tk.transfer_id AND o.id<>tk.id) END AS transfer";

fn activation_name(id: i64) -> &'static str {
    match id {
        1 => "Active",
        2 => "Deactivated",
        4 => "Suspended",
        5 => "Inactive",
        _ => "Unknown",
    }
}
fn revision_state_name(id: i64) -> &'static str {
    match id {
        1 => "Ready",
        2 => "AwaitingApproval",
        3 => "ValidationFailed",
        4 => "Rejected",
        5 => "Draft",
        6 => "Deleted",
        7 => "Error",
        8 => "Pending",
        _ => "Unknown",
    }
}
fn read_lifecycle(row: &PgRow, off: usize, strict: bool) -> Result<Lifecycle> {
    let act: Option<i64> = row.try_get(off + 5)?;
    let legacy_crash = std::env::var("LEGACY_NULL_ACTIVATION_CRASH")
        .map(|v| !v.eq_ignore_ascii_case("false"))
        .unwrap_or(false);
    ensure!(
        !(strict && act.is_none() && legacy_crash),
        "null value was assigned to ident_activationtype (legacy behaviour: HTTP 500)"
    );
    let rev: Option<i64> = row.try_get(off + 8)?;
    Ok(Lifecycle {
        ident_master: row.try_get(off)?,
        ident_revision: row.try_get(off + 1)?,
        revision_effective_from: row.try_get(off + 2)?,
        revision_effective_to: row.try_get(off + 3)?,
        requested_activation_date: row.try_get(off + 4)?,
        activation_type: act.map(|id| (id, activation_name(id).into())),
        ident_activation_type: act.unwrap_or(0),
        last_update_user_ident: row.try_get(off + 6)?,
        last_update_time: row.try_get(off + 7)?,
        revision_state: rev.map(|id| (id, revision_state_name(id).into())),
    })
}
fn text(row: &PgRow, index: usize) -> Result<Option<String>> {
    Ok(row.try_get(index)?)
}
pub(super) fn user_from_row(row: &PgRow, strict: bool) -> Result<Value> {
    Ok(json_shape::user_json(
        row.try_get(0)?,
        &read_lifecycle(row, 9, strict)?,
        text(row, 1)?.as_deref(),
        text(row, 2)?.as_deref(),
        text(row, 3)?.as_deref(),
        text(row, 4)?.as_deref(),
        text(row, 5)?.as_deref(),
        text(row, 6)?.as_deref(),
        text(row, 7)?.as_deref(),
        text(row, 8)?.as_deref(),
    ))
}

/// Users a security graph can reference: everyone, or the owners of one user's profiles.
pub(super) fn raw_users_sql(user: Option<i64>) -> String {
    let filter = match user {
        Some(id) => format!("id IN (SELECT p.user_id FROM permissionprofile p
            JOIN useraccountpermissionprofile a ON a.profile_id=p.id WHERE a.user_id={id})"),
        // Masters plus the rows a graph can reference; other revisions only add cost.
        None => "ident_master IS NULL
            OR id IN (SELECT user_id FROM permissionprofile WHERE user_id IS NOT NULL)
            OR id IN (SELECT DISTINCT ident_lastupdateuser FROM users WHERE ident_lastupdateuser IS NOT NULL)".into(),
    };
    format!("SELECT {USER_COLS},{LC_COLS} FROM USERS WHERE {filter} ORDER BY ID")
}
fn akun_from_row(row: &PgRow, strict: bool) -> Result<Value> {
    Ok(json_shape::akun_json(
        row.try_get(0)?,
        &read_lifecycle(row, 8, strict)?,
        text(row, 1)?.as_deref(),
        text(row, 2)?.as_deref(),
        row.try_get(3)?,
        text(row, 4)?.as_deref(),
        text(row, 5)?.as_deref(),
        text(row, 6)?.as_deref(),
        text(row, 7)?.as_deref(),
    ))
}
fn category_from_row(row: &PgRow, account: Option<Value>) -> Result<Value> {
    Ok(json_shape::category_json(
        row.try_get(0)?,
        text(row, 1)?.as_deref(),
        text(row, 2)?.as_deref(),
        account,
        text(row, 3)?.as_deref(),
        text(row, 4)?.as_deref(),
    ))
}
fn transaksi_from_row(row: &PgRow, category: Option<Value>) -> Result<Value> {
    let mut value = json_shape::transaksi_json(
        row.try_get(0)?,
        text(row, 1)?.as_deref(),
        text(row, 2)?.as_deref(),
        row.try_get(3)?,
        category,
        text(row, 4)?.as_deref(),
        text(row, 5)?.as_deref(),
        text(row, 6)?.as_deref(),
        text(row, 7)?.as_deref(),
        text(row, 8)?.as_deref(),
        text(row, 9)?.as_deref(),
        text(row, 10)?.as_deref(),
    );
    // Only transfers have this member, so other transactions keep the legacy shape.
    if let Ok(Some(transfer)) = row.try_get::<Option<&str>, _>("transfer") {
        value["transfer"] = serde_json::from_str(transfer)?;
    }
    Ok(value)
}

pub(super) async fn load_lifecycle(
    conn: &mut PgConnection,
    table: &str,
    id: i64,
) -> Result<Lifecycle> {
    let row = sqlx::query(&format!("SELECT {LC_COLS} FROM {table} WHERE ID=$1"))
        .bind(id)
        .fetch_one(conn)
        .await?;
    read_lifecycle(&row, 0, true)
}
async fn load_akun_value(conn: &mut PgConnection, id: i64) -> Result<Option<Value>> {
    sqlx::query(&format!(
        "SELECT {AKUN_COLS},{LC_COLS} FROM AKUNKEUANGAN WHERE ID=$1 AND ident_revisionstate IS DISTINCT FROM 6"
    ))
    .bind(id)
    .fetch_optional(conn)
    .await?
    .as_ref()
    .map(|r| akun_from_row(r, true))
    .transpose()
}
async fn load_category_value(conn: &mut PgConnection, id: i64) -> Result<Option<Value>> {
    let Some(row) = sqlx::query(&format!(
        "SELECT {CATEGORY_COLS},ID_AKUNTRANSAKSI FROM CATEGORY WHERE ID=$1"
    ))
    .bind(id)
    .fetch_optional(&mut *conn)
    .await?
    else {
        return Ok(None);
    };
    let account = match row.try_get::<Option<i64>, _>(5)? {
        Some(id) => load_akun_value(conn, id).await?,
        None => None,
    };
    Ok(Some(category_from_row(&row, account)?))
}
async fn transaksi_category(conn: &mut PgConnection, id: i64) -> Result<Option<Value>> {
    let id: Option<i64> =
        sqlx::query_scalar("SELECT CATEGORY_ID FROM TRANSAKSIKEUANGAN WHERE ID=$1")
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
    match id {
        Some(id) => load_category_value(conn, id).await,
        None => Ok(None),
    }
}

/// Request-local relation snapshot: at most three SELECTs, regardless of the
/// transaction count. A category may belong to a different account, so hydrate
/// its actual account instead of assuming it is the list's owning account.
struct TransactionList {
    rows: Vec<PgRow>,
    categories: HashMap<i64, Value>,
}

async fn load_transaction_list(conn: &mut PgConnection, account: i64, email: &str) -> Result<TransactionList> {
    let rows = sqlx::query(&format!("SELECT {TK_COLS},CATEGORY_ID,{TRANSFER_COL} FROM TRANSAKSIKEUANGAN tk WHERE tk.archived_at IS NULL AND tk.ID_AKUNTRANSAKSI=$1 \
        AND EXISTS(SELECT 1 FROM AKUNKEUANGAN ak,USERS u WHERE u.ID=ak.ID_USER AND u.ident_master IS NULL AND ak.ident_revisionstate IS DISTINCT FROM 6 AND ak.IDENT_MASTER IS NULL AND ak.ID=$1 AND u.EMAIL=$2) ORDER BY tk.TRANSAKSI_DATE DESC"))
        .bind(account).bind(email).fetch_all(&mut *conn).await?;
    with_categories(conn, rows, email).await
}

/// Filtered counterpart of `load_transaction_list`. SQL text comes only from
/// constants; every request value is a bind parameter.
async fn query_transaction_list(conn: &mut PgConnection, account: i64, email: &str, query: &ListQuery)
    -> Result<(TransactionList, serde_json::Map<String, Value>)> {
    let mut extra = serde_json::Map::new();
    if query.page.is_some() {
        let mut sql = QueryBuilder::new("SELECT COUNT(*),COALESCE(SUM(tk.nominal) FILTER (WHERE tk.jenis=1 AND tk.transfer_id IS NULL),0)::text,\
            COALESCE(SUM(tk.nominal) FILTER (WHERE tk.jenis=2 AND tk.transfer_id IS NULL),0)::text");
        push_transaction_filter(&mut sql, account, email, query);
        let row = sql.build().fetch_one(&mut *conn).await?;
        if let Some(pagination) = query.pagination(row.try_get(0)?) {
            extra.insert("pagination".into(), pagination);
        }
        extra.insert("summary".into(), list_query::summary(row.try_get(1)?, row.try_get(2)?));
    }
    let mut sql = QueryBuilder::new(format!("SELECT {TK_COLS},CATEGORY_ID,{TRANSFER_COL}"));
    push_transaction_filter(&mut sql, account, email, query);
    let column = match query.sort_by {
        "nominal" => "tk.nominal",
        "name" => "LOWER(tk.name)",
        _ => "tk.transaksi_date",
    };
    let direction = if query.descending { "DESC" } else { "ASC" };
    // The ID keeps rows with equal values from moving between pages.
    sql.push(format!(" ORDER BY {column} {direction} NULLS LAST,tk.id {direction}"));
    if let Some((limit, offset)) = query.offset() {
        sql.push(" LIMIT ").push_bind(limit).push(" OFFSET ").push_bind(offset);
    }
    let rows = sql.build().fetch_all(&mut *conn).await?;
    Ok((with_categories(conn, rows, email).await?, extra))
}

const OWNED: &str = "u.ident_master IS NULL AND ak.ident_master IS NULL AND ak.ident_revisionstate IS DISTINCT FROM 6 AND u.email=";

fn push_transaction_filter<'a>(sql: &mut QueryBuilder<'a, Postgres>, account: i64, email: &'a str, query: &'a ListQuery) {
    sql.push(" FROM transaksikeuangan tk WHERE tk.archived_at IS NULL AND tk.id_akuntransaksi=").push_bind(account)
        .push(" AND EXISTS(SELECT 1 FROM akunkeuangan ak JOIN users u ON u.id=ak.id_user WHERE ak.id=").push_bind(account)
        .push(" AND ").push(OWNED).push_bind(email).push(")");
    if let Some(direction) = query.direction {
        sql.push(" AND tk.jenis=").push_bind(direction);
    }
    if let Some(category) = query.category_id {
        sql.push(" AND tk.category_id=").push_bind(category);
    }
    // Days refer to transactionDate as returned (see utc_ts!). Converting the
    // bound instead of the column keeps the account/date index usable.
    if let Some(from) = &query.date_from {
        sql.push(" AND tk.transaksi_date>=((").push_bind(from)
            .push("::text::timestamp AT TIME ZONE 'UTC') AT TIME ZONE 'Asia/Jakarta')");
    }
    if let Some(to) = &query.date_to {
        sql.push(" AND tk.transaksi_date<(((").push_bind(to)
            .push("::text::timestamp+INTERVAL '1 day') AT TIME ZONE 'UTC') AT TIME ZONE 'Asia/Jakarta')");
    }
    if let Some(search) = &query.search {
        // strpos, unlike LIKE, gives % and _ no special meaning.
        sql.push(" AND (");
        for column in ["tk.name", "tk.description", "tk.internalreference", "tk.externalreference", "tk.nominal::text"] {
            sql.push("strpos(LOWER(").push(column).push("),LOWER(").push_bind(search).push("))>0 OR ");
        }
        sql.push("tk.category_id IN (SELECT c.id FROM category c JOIN akunkeuangan ak ON ak.id=c.id_akuntransaksi \
            JOIN users u ON u.id=ak.id_user WHERE c.archived_at IS NULL AND ").push(OWNED).push_bind(email)
            .push(" AND strpos(LOWER(c.category_name),LOWER(").push_bind(search).push("))>0))");
    }
}

async fn with_categories(conn: &mut PgConnection, rows: Vec<PgRow>, email: &str) -> Result<TransactionList> {
    let mut category_ids = HashSet::new();
    for row in &rows {
        if let Some(id) = row.try_get::<Option<i64>, _>(11)? { category_ids.insert(id); }
    }
    let mut categories = HashMap::new();
    if !category_ids.is_empty() {
        let category_rows = sqlx::query(&format!("SELECT {CATEGORY_COLS},ID_AKUNTRANSAKSI FROM CATEGORY WHERE ID=ANY($1) AND archived_at IS NULL
            AND id_akuntransaksi IN (SELECT ak.id FROM akunkeuangan ak JOIN users u ON u.id=ak.id_user
            WHERE u.email=$2 AND u.ident_master IS NULL AND ak.ident_master IS NULL AND ak.ident_revisionstate IS DISTINCT FROM 6)"))
            .bind(category_ids.into_iter().collect::<Vec<_>>()).bind(email).fetch_all(&mut *conn).await?;
        let mut account_ids = HashSet::new();
        for row in &category_rows {
            if let Some(id) = row.try_get::<Option<i64>, _>(5)? { account_ids.insert(id); }
        }
        let mut accounts = HashMap::new();
        if !account_ids.is_empty() {
            for row in sqlx::query(&format!("SELECT {AKUN_COLS},{LC_COLS} FROM AKUNKEUANGAN WHERE ID=ANY($1)"))
                .bind(account_ids.into_iter().collect::<Vec<_>>()).fetch_all(&mut *conn).await? {
                accounts.insert(row.try_get::<i64, _>(0)?, akun_from_row(&row, true)?);
            }
        }
        for row in category_rows {
            let account = row.try_get::<Option<i64>, _>(5)?.and_then(|id| accounts.get(&id)).cloned();
            categories.insert(row.try_get::<i64, _>(0)?, category_from_row(&row, account)?);
        }
    }
    Ok(TransactionList { rows, categories })
}

impl TransactionList {
    fn into_values(self) -> Result<Vec<Value>> {
        self.rows.into_iter().map(|row| {
            let category = row.try_get::<Option<i64>, _>(11)?.and_then(|id| self.categories.get(&id)).cloned();
            transaksi_from_row(&row, category)
        }).collect()
    }

    /// `extra` members follow the two legacy ones; it is empty for legacy requests.
    fn into_json_bytes(self, account: i64, extra: serde_json::Map<String, Value>) -> Result<Vec<u8>> {
        // Repeated nested relations are encoded once. Keep only one transaction
        // Value at a time rather than a 100k-element, deeply cloned JSON tree.
        let categories: HashMap<i64, Vec<u8>> = self.categories.into_iter()
            .map(|(id, value)| Ok((id, serde_json::to_vec(&value)?))).collect::<Result<_>>()?;
        let mut output = Vec::new();
        output.extend_from_slice(b"{\"data\":[");
        for (index, row) in self.rows.into_iter().enumerate() {
            if index != 0 { output.push(b','); }
            let category = row.try_get::<Option<i64>, _>(11)?.and_then(|id| categories.get(&id));
            let value = transaksi_from_row(&row, None)?;
            // Field names/order and scalar formatting still come exclusively
            // from json_shape::transaksi_json, shared with detail/write APIs.
            output.push(b'{');
            for (field_index, (key, value)) in value.as_object().context("transaction JSON object")?.iter().enumerate() {
                if field_index != 0 { output.push(b','); }
                serde_json::to_writer(&mut output, key)?;
                output.push(b':');
                if key == "category" {
                    output.extend_from_slice(category.map(Vec::as_slice).unwrap_or(b"null"));
                } else {
                    serde_json::to_writer(&mut output, value)?;
                }
            }
            output.push(b'}');
        }
        output.extend_from_slice(b"],\"IdAkun\":");
        serde_json::to_writer(&mut output, &account)?;
        for (key, value) in &extra {
            output.push(b',');
            serde_json::to_writer(&mut output, key)?;
            output.push(b':');
            serde_json::to_writer(&mut output, value)?;
        }
        output.push(b'}');
        Ok(output)
    }
}
async fn converted_lifecycle(
    conn: &mut PgConnection,
    table: &str,
    input: &crate::lifecycle::LifecycleRequest,
    actor: Option<i64>,
    create: bool,
) -> Result<Lifecycle> {
    if (create && input.ident_entity > 0) || (!create && input.ident_entity <= 0) {
        return Err(Rejected::Invalid.into());
    }
    let mut lc = if input.ident_entity > 0 {
        lc_sql::lock_master(conn, table, input.ident_entity).await?;
        if sqlx::query_scalar::<_,bool>(&format!("SELECT EXISTS(SELECT FROM {table} WHERE id=
            (SELECT coalesce(ident_master,id) FROM {table} WHERE id=$1) AND ident_revisionstate=6)"))
            .bind(input.ident_entity).fetch_one(&mut *conn).await? {
            return Err(Rejected::Missing.into());
        }
        load_lifecycle(conn, table, input.ident_entity).await?
    } else {
        Lifecycle::default()
    };
    lc.activation_type = match input.activation_id() {
        Some(id) if !matches!(id, 1 | 2 | 4 | 5) => return Err(Rejected::Invalid.into()),
        Some(id) => {
            let name: String = sqlx::query_scalar(
                "SELECT TYPENAME FROM ACTIVATIONTYPE WHERE IDENT_ACTIVATIONTYPE=$1",
            )
            .bind(id)
            .fetch_one(&mut *conn)
            .await?;
            Some((id, name))
        }
        None if create => Some((1, "Active".into())),
        None => lc.activation_type.clone().or(Some((5, "Inactive".into()))),
    };
    lc.ident_activation_type = lc.activation_type.as_ref().map(|v| v.0).unwrap_or(0);
    lc.requested_activation_date = input.requested_activation_date.map(|v| v.to_string());
    lc.last_update_user_ident = actor;
    Ok(lc)
}
async fn write_entity_response(
    conn: &mut PgConnection,
    table: &str,
    id: i64,
    transient: bool,
) -> Result<Value> {
    let cols = if table == "USERS" {
        USER_COLS
    } else {
        AKUN_COLS
    };
    let row = sqlx::query(&format!("SELECT {cols},{LC_COLS} FROM {table} WHERE ID=$1"))
        .bind(id)
        .fetch_one(conn)
        .await?;
    let mut value = if table == "USERS" {
        user_from_row(&row, false)?
    } else {
        akun_from_row(&row, false)?
    };
    if transient {
        value["identActivationType"] = json!(0);
    }
    Ok(value)
}

async fn user_fields(conn: &mut PgConnection, id: i64) -> Result<Fields> {
    let row = sqlx::query("SELECT NAME,EMAIL,USERNAME,PWD,PASSWORD,SALT,TO_CHAR(CREATEDDATE,'YYYY-MM-DD HH24:MI:SS'),TO_CHAR(UPDATEDDATE,'YYYY-MM-DD HH24:MI:SS') FROM USERS WHERE ID=$1")
        .bind(id).fetch_one(conn).await?;
    [
        "NAME",
        "EMAIL",
        "USERNAME",
        "PWD",
        "PASSWORD",
        "SALT",
        "CREATEDDATE",
        "UPDATEDDATE",
    ]
    .iter()
    .enumerate()
    .map(|(i, name)| Ok((*name, text(&row, i)?)))
    .collect()
}

/// Hash before taking a connection, row lock or administrator lock: Argon2 work
/// is queued. Blank passwords are left to `save_user`.
async fn encode_password(req: &UsersRequest) -> Result<Option<String>> {
    match req.password.as_deref().filter(|v| !v.trim().is_empty()) {
        Some(password) => Ok(Some(super::password::encode(password).await?)),
        None => Ok(None),
    }
}

/// `encoded` is the result of `encode_password` for the same request.
async fn save_user(conn: &mut PgConnection, req: UsersRequest, encoded: Option<String>, create: bool) -> Result<Value> {
    let input = crate::lifecycle::LifecycleRequest::from_value(&req.lifecycle_entity).map_err(|_| Rejected::Invalid)?;
    let lc = converted_lifecycle(conn, "USERS", &input, req.actor_ident, create).await?;
    if !create && lc.revision_state.as_ref().map(|v|v.0)==Some(6) {
        return Err(Rejected::Missing.into());
    }
    let email = req.email.as_deref().filter(|v| !v.trim().is_empty()).ok_or(Rejected::Invalid)?;
    let master = lc.ident_master.unwrap_or(input.ident_entity);
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(email).execute(&mut *conn).await?;
    if sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT FROM users WHERE email=$1 AND ident_master IS NULL AND id<>$2)")
        .bind(email).bind(master).fetch_one(&mut *conn).await? {
        return Err(Rejected::Conflict.into());
    }
    let creates_revision = !create
        && lc.ident_master.is_none()
        && !(lc.activation_type.as_ref().map(|v| v.0) == Some(5)
            && lc_sql::has_future(conn, "USERS", input.ident_entity).await?);
    let (salt, pwd, password) = if create {
        (None, Some(encoded.ok_or(Rejected::Invalid)?), None)
    } else if req.password.as_deref().is_some_and(|p| !p.is_empty()) {
        (None, Some(encoded.ok_or(Rejected::Invalid)?), None)
    } else {
        // A past revision holds a past password; only a pending one keeps its own.
        let row = sqlx::query("SELECT SALT,PWD,PASSWORD FROM USERS WHERE ID=(SELECT CASE
            WHEN ident_master IS NULL OR revision_effective_from IS NULL THEN id ELSE ident_master END FROM users WHERE id=$1)")
            .bind(input.ident_entity).fetch_one(&mut *conn).await?;
        (text(&row,0)?, text(&row,1)?, text(&row,2)?)
    };
    let created_date=if create { None } else {
        sqlx::query_scalar::<_,Option<String>>("SELECT createddate::text FROM users WHERE id=$1")
            .bind(input.ident_entity).fetch_one(&mut *conn).await?
    };
    let fields = vec![
        ("NAME", req.name.clone()),
        ("EMAIL", req.email.clone()),
        ("USERNAME", req.username.clone()),
        ("PWD", pwd),
        ("PASSWORD", password),
        ("SALT", salt),
        ("CREATEDDATE", created_date),
        ("UPDATEDDATE", (!create).then(crate::util::app_now_string)),
    ];
    let assignments = super::postgres_security::prepare_assignments(conn,&req).await?;
    if !create {
        super::postgres_security::replace_assignments(conn,input.ident_entity,&assignments.ids).await?;
    }
    let (id, written) = lc_sql::persist(
        conn,
        "USERS",
        "users_sequence",
        input.ident_entity,
        lc,
        fields,
        create,
    )
    .await?;
    if create {
        super::postgres_security::replace_assignments(conn,id,&assignments.ids).await?;
        let revision: i64=sqlx::query_scalar("SELECT ident_revision FROM users WHERE id=$1")
            .bind(id).fetch_one(&mut *conn).await?;
        super::postgres_security::copy_assignments(conn,id,revision).await?;
    }
    for profile in &assignments.individual {
        sqlx::query("UPDATE permissionprofile SET user_id=$2 WHERE id=$1")
            .bind(profile).bind(id).execute(&mut *conn).await?;
        audit::record(conn, audit::Kind::Profile, &[(audit::CREATED, *profile)]).await?;
    }
    audit::record(conn, audit::Kind::User, &written).await?;
    let mut value = write_entity_response(conn, "USERS", id, create || creates_revision).await?;
    value["name"] = json!(req.name);
    value["email"] = json!(req.email);
    value["username"] = json!(req.username);
    Ok(value)
}

/// Relations are repeated in every list row, so one long text multiplies the
/// response size. 4,000 characters is the standard Oracle VARCHAR2 limit.
const MAX_TEXT_CHARS: usize = 4_000;
fn bounded_text(values: &[&Option<String>]) -> Result<()> {
    ensure!(values.iter().all(|v| v.as_ref().is_none_or(|v| v.chars().count() <= MAX_TEXT_CHARS)), Rejected::Invalid);
    Ok(())
}

async fn save_account(
    conn: &mut PgConnection,
    req: AkunKeuanganRequest,
    email: &str,
    create: bool,
) -> Result<Value> {
    bounded_text(&[&req.name, &req.description])?;
    let input = crate::lifecycle::LifecycleRequest::from_value(&req.lifecycle_entity).map_err(|_| Rejected::Invalid)?;
    // Check ownership first, so another user's account looks like a missing one.
    if !create && input.ident_entity > 0 {
        finance::lock_account(conn, input.ident_entity, req.actor_ident.ok_or(Rejected::Invalid)?).await?;
    }
    let lc = converted_lifecycle(conn, "AKUNKEUANGAN", &input, req.actor_ident, create).await?;
    let number = if create {
        Some(crate::util::create_account_number(req.account_type).map_err(|_| Rejected::Invalid)?)
    } else {
        sqlx::query_scalar("SELECT ACCOUNT_NUMBER FROM AKUNKEUANGAN WHERE ID=$1 AND ident_revisionstate IS DISTINCT FROM 6")
            .bind(input.ident_entity)
            .fetch_one(&mut *conn)
            .await?
    };
    if create && req.name.as_deref().map(str::trim).unwrap_or("").is_empty() {
        return Err(super::ValidationError("'Name' is mandatory.".into()).into());
    }
    let actor =
        match req.actor_ident {
            Some(id) => Some(id),
            None if !email.is_empty() => sqlx::query_scalar(
                "SELECT ID FROM USERS WHERE EMAIL=$1 AND IDENT_MASTER IS NULL AND ident_activationtype=1 AND ident_revisionstate=1 ORDER BY ID LIMIT 1",
            )
            .bind(email)
            .fetch_optional(&mut *conn)
            .await?,
            None => None,
        };
    let owner = actor.ok_or(Rejected::Missing)?;
    sqlx::query("SELECT id FROM users WHERE id=$1 AND ident_master IS NULL AND ident_activationtype=1 AND ident_revisionstate=1 FOR SHARE")
        .bind(owner).fetch_optional(&mut *conn).await?.ok_or(Rejected::Missing)?;
    let fields = vec![
        ("NAME", req.name.clone()),
        ("DESCRIPTION", req.description.clone()),
        ("ID_USER", actor.map(|v| v.to_string())),
        ("SALDO", if create { Some("0".into()) } else {
            sqlx::query_scalar("SELECT saldo::text FROM akunkeuangan WHERE id=$1")
                .bind(input.ident_entity).fetch_one(&mut *conn).await?
        }),
        ("ACCOUNT_NUMBER", number),
        ("CREATEDDATE", None),
        ("UPDATEDDATE", None),
    ];
    let (id, written) = lc_sql::persist(
        conn,
        "AKUNKEUANGAN",
        "seq_account_composite",
        input.ident_entity,
        lc,
        fields,
        create,
    )
    .await?;
    audit::record(conn, audit::Kind::Account, &written).await?;
    let mut value = write_entity_response(conn, "AKUNKEUANGAN", id, true).await?;
    value["name"] = json!(req.name);
    value["description"] = json!(req.description);
    Ok(value)
}

fn relation_id(value: &Option<Value>) -> Option<i64> {
    value
        .as_ref()
        .and_then(|v| v.get("id").or_else(|| v.get("entityIdent")))
        .and_then(|v| {
            v.as_i64()
                .or_else(|| v.as_str().and_then(|v| v.parse().ok()))
        })
        .map(|v| v.max(0))
}
fn request_account_json(value: &Option<Value>) -> Option<Value> {
    value.as_ref().map(|input| {
        let mut output = json_shape::akun_stub(relation_id(value).unwrap_or(0));
        for key in [
            "name",
            "description",
            "idUser",
            "saldo",
            "accountNumber",
            "createdDate",
            "updatedDate",
            "identMaster",
            "identRevision",
            "revisionEffectiveFrom",
            "revisionEffectiveTo",
            "requestedActivationDate",
            "activationType",
            "revisionState",
            "identActivationType",
            "lastUpdateUserIdent",
            "lastUpdateTime",
        ] {
            if let Some(v) = input.get(key) {
                output[key] = v.clone();
            }
        }
        output
    })
}
fn request_category_json(value: &Option<Value>) -> Result<Option<Value>> {
    value
        .as_ref()
        .map(|value| {
            let cat: CategoryRequest = serde_json::from_value(value.clone())?;
            Ok(json_shape::category_json(
                cat.id,
                cat.category_name.as_deref(),
                cat.category_type.as_ref().map(|v| v.to_string()).as_deref(),
                request_account_json(&cat.akun_keuangan),
                cat.created_date
                    .map(|v| v.strftime("%Y-%m-%d %H:%M:%S%.9f").to_string())
                    .as_deref(),
                cat.updated_date
                    .map(|v| v.strftime("%Y-%m-%d %H:%M:%S%.9f").to_string())
                    .as_deref(),
            ))
        })
        .transpose()
}
fn timestamp_to_sql(value: Option<jiff::Timestamp>) -> Option<String> {
    value.map(|v| {
        let offset = std::env::var("APP_UTC_OFFSET_MINUTES")
            .ok()
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        (jiff::tz::Offset::UTC.to_datetime(v) + jiff::SignedDuration::from_mins(offset.clamp(-1439,1439)))
            .strftime("%Y-%m-%d %H:%M:%S%.9f")
            .to_string()
    })
}

async fn save_category(
    conn: &mut PgConnection,
    cat: CategoryRequest,
    create: bool,
) -> Result<Value> {
    ensure!(!(create && cat.id > 0), "detached entity passed to persist");
    bounded_text(&[&cat.category_name])?;
    let id = if create {
        lc_sql::next_seq(conn, "category_sequence").await?
    } else {
        cat.id
    };
    let (previous, created, updated) = if create {
        (
            None,
            Some(crate::util::app_now_string()),
            timestamp_to_sql(cat.updated_date),
        )
    } else {
        let row = sqlx::query("SELECT ID_AKUNTRANSAKSI,TO_CHAR(CREATEDDATE,'YYYY-MM-DD HH24:MI:SS.US'),TO_CHAR(UPDATEDDATE,'YYYY-MM-DD HH24:MI:SS.US') FROM CATEGORY WHERE ID=$1 FOR UPDATE")
            .bind(id).fetch_one(&mut *conn).await?;
        (
            row.try_get::<Option<i64>, _>(0)?,
            text(&row, 1)?,
            text(&row, 2)?,
        )
    };
    let fields = vec![
        ("CATEGORY_NAME", cat.category_name.clone()),
        (
            "CATEGORY_TYPE",
            cat.category_type.as_ref().map(|v| v.to_string()),
        ),
        (
            "ID_AKUNTRANSAKSI",
            relation_id(&cat.akun_keuangan).map(|v| v.to_string()),
        ),
        ("CREATEDDATE", created),
        ("UPDATEDDATE", updated),
    ];
    lc_sql::write_fields(conn, "CATEGORY", id, &fields, create).await?;
    audit::record(conn, audit::Kind::Category, &[(if create { audit::CREATED } else { audit::UPDATED }, id)]).await?;
    let row = sqlx::query(&format!("SELECT {CATEGORY_COLS} FROM CATEGORY WHERE ID=$1"))
        .bind(id)
        .fetch_one(&mut *conn)
        .await?;
    let account = if create || previous != relation_id(&cat.akun_keuangan) {
        request_account_json(&cat.akun_keuangan)
    } else {
        match relation_id(&cat.akun_keuangan) {
            Some(id) => load_akun_value(conn, id).await?,
            None => None,
        }
    };
    let mut response = category_from_row(&row, account)?;
    response["category_type"] =
        json_shape::fmt_decimal(cat.category_type.as_ref().map(|v| v.to_string()).as_deref());
    Ok(response)
}
async fn save_transaksi(
    conn: &mut PgConnection,
    tk: TransaksiKeuanganRequest,
    create: bool,
) -> Result<Value> {
    ensure!(!(create && tk.id > 0), "detached entity passed to persist");
    bounded_text(&[&tk.name, &tk.description, &tk.externalreference])?;
    let id = if create {
        lc_sql::next_seq(conn, "transaksikeuangan_sequence").await?
    } else {
        tk.id
    };
    let (previous, created, updated, external, internal) = if create {
        (
            None,
            Some(crate::util::app_now_string()),
            timestamp_to_sql(tk.updated_date),
            tk.externalreference.clone(),
            Some(crate::util::generate_internal_reference(
                crate::util::app_now(),
            )),
        )
    } else {
        let row = sqlx::query("SELECT CATEGORY_ID,TO_CHAR(CREATEDDATE,'YYYY-MM-DD HH24:MI:SS'),TO_CHAR(UPDATEDDATE,'YYYY-MM-DD HH24:MI:SS'),EXTERNALREFERENCE,INTERNALREFERENCE FROM TRANSAKSIKEUANGAN WHERE ID=$1 FOR UPDATE")
            .bind(id).fetch_one(&mut *conn).await?;
        (
            row.try_get::<Option<i64>, _>(0)?,
            text(&row, 1)?,
            text(&row, 2)?,
            text(&row, 3)?,
            text(&row, 4)?,
        )
    };
    let fields = vec![
        ("NAME", tk.name.clone()),
        ("DESCRIPTION", tk.description.clone()),
        (
            "ID_AKUNTRANSAKSI",
            tk.id_akun_keuangan.map(|v| v.to_string()),
        ),
        ("JENIS", tk.jenis.as_ref().map(|v| v.to_string())),
        ("NOMINAL", tk.nominal.as_ref().map(|v| v.to_string())),
        (
            "CATEGORY_ID",
            relation_id(&tk.category).map(|v| v.to_string()),
        ),
        ("CREATEDDATE", created),
        ("UPDATEDDATE", updated),
        ("TRANSAKSI_DATE", timestamp_to_sql(tk.transaction_date)),
        ("EXTERNALREFERENCE", external),
        ("INTERNALREFERENCE", internal),
    ];
    lc_sql::write_fields(conn, "TRANSAKSIKEUANGAN", id, &fields, create).await?;
    audit::record(conn, audit::Kind::Transaction, &[(if create { audit::CREATED } else { audit::UPDATED }, id)]).await?;
    let row = sqlx::query(&format!(
        "SELECT {TK_COLS} FROM TRANSAKSIKEUANGAN WHERE ID=$1"
    ))
    .bind(id)
    .fetch_one(&mut *conn)
    .await?;
    let category = if create || previous != relation_id(&tk.category) {
        request_category_json(&tk.category)?
    } else {
        transaksi_category(conn, id).await?
    };
    let mut response = transaksi_from_row(&row, category)?;
    response["name"] = json!(tk.name);
    response["description"] = json!(tk.description);
    if create {
        response["externalreference"] = json!(tk.externalreference);
    }
    response["jenis"] =
        json_shape::fmt_decimal(tk.jenis.as_ref().map(|v| v.to_string()).as_deref());
    response["nominal"] =
        json_shape::fmt_decimal(tk.nominal.as_ref().map(|v| v.to_string()).as_deref());
    Ok(response)
}

impl Repository for PostgresRepo {
    fn session_version<'a>(&'a self,email:&'a str) -> BoxFut<'a,Option<String>> {
        Box::pin(async move {
            let versions = sqlx::query_scalar("SELECT session_version::text FROM users WHERE email=$1
                AND ident_master IS NULL AND ident_activationtype=1 AND ident_revisionstate=1 LIMIT 2")
                .bind(email).fetch_all(&self.pool).await?;
            Ok(if versions.len()==1 { versions.into_iter().next() } else { None })
        })
    }
    fn end_sessions<'a>(&'a self, email: &'a str) -> BoxFut<'a, ()> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            sqlx::query("UPDATE users SET session_version=gen_random_uuid() WHERE email=$1 AND ident_master IS NULL")
                .bind(email).execute(&mut *tx).await?;
            audit::record_session(&mut tx, email, audit::Session::Logout).await?;
            tx.commit().await?;
            Ok(())
        })
    }
    fn login_session<'a>(&'a self,email:&'a str,password:&'a str,v2:bool) -> BoxFut<'a,Option<String>> {
        Box::pin(self.check_password(email,password,v2))
    }
    fn finance_change<'a>(&'a self, email: &'a str, change: Change) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let result = finance::apply(&mut tx, email, change).await?;
            tx.commit().await?;
            Ok(result)
        })
    }
    fn remove_user<'a>(&'a self, email: &'a str, id: i64) -> BoxFut<'a, bool> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            super::postgres_security::lock_admins(&mut tx).await?;
            super::postgres_security::require_function(&mut tx, email, "UserAccount", 4).await?;
            let Some(row) = sqlx::query("SELECT email,ident_master,ident_revisionstate,
                revision_effective_from IS NULL AND revision_effective_to IS NULL
                FROM users WHERE id=$1 FOR UPDATE").bind(id).fetch_optional(&mut *tx).await?
                else { return Ok(false) };
            if row.try_get::<Option<i64>,_>(2)? == Some(6) { return Ok(false); }
            if row.try_get::<Option<i64>,_>(1)?.is_some() {
                if !row.try_get::<bool,_>(3)? || row.try_get::<Option<i64>,_>(2)? != Some(1) {
                    return Err(Rejected::Conflict.into());
                }
            } else if text(&row,0)?.as_deref() == Some(email) || sqlx::query_scalar::<_,bool>(
                "SELECT EXISTS(SELECT FROM akunkeuangan WHERE id_user=$1 AND ident_master IS NULL AND ident_revisionstate IS DISTINCT FROM 6)")
                .bind(id).fetch_one(&mut *tx).await? {
                return Err(Rejected::Conflict.into());
            }
            sqlx::query("UPDATE users SET ident_revisionstate=6,ident_activationtype=2,lastupdatetime=LOCALTIMESTAMP,
                ident_lastupdateuser=(SELECT id FROM users WHERE email=$2 AND ident_master IS NULL) WHERE id=$1")
                .bind(id).bind(email).execute(&mut *tx).await?;
            audit::record(&mut tx, audit::Kind::User, &[(audit::DELETED, id)]).await?;
            tx.commit().await?;
            Ok(true)
        })
    }
    fn fetch_all_user_models(&self) -> BoxFut<'_, Vec<Value>> {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await?;
            let graph = super::postgres_security_graph::SecurityGraph::load(&mut conn, None).await?;
            graph.master_users()
        })
    }
    fn create_user_model<'a>(&'a self,req:UsersRequest)->BoxFut<'a,Value> {
        Box::pin(async move {
            let encoded=encode_password(&req).await?;
            let mut tx=self.pool.begin().await?;
            let raw=save_user(&mut tx,req,encoded,true).await?;
            let model=super::postgres_security::assemble_user(&mut tx,raw).await?;
            tx.commit().await?; Ok(model)
        })
    }
    fn update_user_model<'a>(&'a self,req:UsersRequest)->BoxFut<'a,Value> {
        Box::pin(async move {
            let encoded=encode_password(&req).await?;
            let mut tx=self.pool.begin().await?;
            let admins=super::postgres_security::lock_admins(&mut tx).await?;
            let raw=save_user(&mut tx,req,encoded,false).await?;
            admins.ensure_remain(&mut tx).await?;
            let model=super::postgres_security::assemble_user(&mut tx,raw).await?;
            tx.commit().await?; Ok(model)
        })
    }
    fn user_model<'a>(&'a self,raw:Value)->BoxFut<'a,Value> {
        Box::pin(async move { let mut conn=self.pool.acquire().await?; super::postgres_security::assemble_user(&mut conn,raw).await })
    }
    fn require_function<'a>(&'a self,email:&'a str,function:&'a str,minimum:i64)->BoxFut<'a,()> {
        Box::pin(async move { let mut conn=self.pool.acquire().await?; super::postgres_security::require_function(&mut conn,email,function,minimum).await })
    }
    fn security_query<'a>(&'a self,query:crate::security::SecurityQuery,email:&'a str)->BoxFut<'a,Value> {
        Box::pin(async move { self.security_read(query,email).await })
    }
    fn security_write<'a>(&'a self,command:crate::security::SecurityWrite,email:&'a str)->BoxFut<'a,Value> {
        Box::pin(async move { self.security_mutate(command,email).await })
    }
    fn resolve_actor_ident<'a>(&'a self, email: &'a str) -> BoxFut<'a, Option<i64>> {
        Box::pin(async move {
            Ok(sqlx::query_scalar(
                "SELECT ID FROM USERS WHERE EMAIL=$1 AND IDENT_MASTER IS NULL AND ident_activationtype=1 AND ident_revisionstate=1 ORDER BY ID LIMIT 1",
            )
            .bind(email)
            .fetch_optional(&self.pool)
            .await?)
        })
    }
    fn get_system_prop_bool<'a>(&'a self, name: &'a str) -> BoxFut<'a, bool> {
        Box::pin(async move {
            let value: Option<Option<String>> =
                sqlx::query_scalar("SELECT PROPVALUE FROM SYSTEMPROP WHERE PROPNAME=$1")
                    .bind(name)
                    .fetch_optional(&self.pool)
                    .await?;
            Ok(value
                .flatten()
                .map(|v| v.eq_ignore_ascii_case("true"))
                .unwrap_or(false))
        })
    }
    fn authenticate_user_by_email<'a>(
        &'a self,
        email: &'a str,
        password: &'a str,
    ) -> BoxFut<'a, bool> {
        Box::pin(async move { Ok(self.check_password(email,password,false).await?.is_some()) })
    }
    fn authenticate_user_v2<'a>(&'a self, email: &'a str, password: &'a str) -> BoxFut<'a, bool> {
        Box::pin(async move { Ok(self.check_password(email,password,true).await?.is_some()) })
    }
    fn fetch_all_users(&self) -> BoxFut<'_, Vec<Value>> {
        Box::pin(async move {
            sqlx::query(&format!(
                "SELECT {USER_COLS},{LC_COLS} FROM USERS WHERE IDENT_MASTER IS NULL ORDER BY ID"
            ))
            .fetch_all(&self.pool)
            .await?
            .iter()
            .map(|row| user_from_row(row, true))
            .collect()
        })
    }
    fn fetch_user_by_id<'a>(&'a self, id: i64) -> BoxFut<'a, Option<Value>> {
        Box::pin(async move {
            sqlx::query(&format!(
                "SELECT {USER_COLS},{LC_COLS} FROM USERS WHERE ID=$1"
            ))
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .as_ref()
            .map(|row| user_from_row(row, true))
            .transpose()
        })
    }
    fn create_user<'a>(&'a self, req: UsersRequest) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let encoded = encode_password(&req).await?;
            let mut tx = self.pool.begin().await?;
            let value = save_user(&mut tx, req, encoded, true).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn update_user<'a>(&'a self, req: UsersRequest) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let encoded = encode_password(&req).await?;
            let mut tx = self.pool.begin().await?;
            let value = save_user(&mut tx, req, encoded, false).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn change_password<'a>(&'a self, id: i64, new_password: &'a str) -> BoxFut<'a, Value> {
        self.change_password_as(id, new_password, None)
    }
    fn change_password_as<'a>(&'a self, id: i64, new_password: &'a str, actor: Option<i64>) -> BoxFut<'a, Value> {
        Box::pin(async move {
            // Hash before taking a connection and row lock: Argon2 work is queued.
            let encoded = super::password::encode(new_password).await?;
            let mut tx = self.pool.begin().await?;
            lc_sql::lock_master(&mut tx, "USERS", id).await?;
            let mut lc = load_lifecycle(&mut tx, "USERS", id).await?;
            if actor.is_some() { lc.last_update_user_ident = actor; }
            if lc.ident_master.is_some() || lc.revision_state.as_ref().map(|v|v.0)==Some(6) {
                return Err(Rejected::Missing.into());
            }
            let mut fields = user_fields(&mut tx, id).await?;
            let creates_revision = lc.ident_master.is_none()
                && !(lc.activation_type.as_ref().map(|v| v.0) == Some(5)
                    && lc_sql::has_future(&mut tx, "USERS", id).await?);
            for (key, value) in &mut fields {
                match *key {
                    "PWD" => *value = Some(encoded.clone()),
                    "SALT" | "PASSWORD" => *value = None,
                    _ => {}
                }
            }
            let (id, written) =
                lc_sql::persist(&mut tx, "USERS", "users_sequence", id, lc, fields, false).await?;
            audit::record(&mut tx, audit::Kind::User, &written).await?;
            let value = write_entity_response(&mut tx, "USERS", id, creates_revision).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn delete_user<'a>(&'a self, id: i64) -> BoxFut<'a, bool> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            lc_sql::lock_master(&mut tx, "USERS", id).await?;
            let lc = load_lifecycle(&mut tx, "USERS", id).await?;
            ensure!(
                lc.revision_state.as_ref().map(|v| v.0) == Some(1)
                    && lc.revision_effective_from.is_none()
                    && lc.revision_effective_to.is_none(),
                "lifecycle.not.allowed.to.delete.revision"
            );
            sqlx::query("UPDATE USERS SET IDENT_REVISIONSTATE=6 WHERE ID=$1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            audit::record(&mut tx, audit::Kind::User, &[(audit::DELETED, id)]).await?;
            tx.commit().await?;
            Ok(true)
        })
    }
    fn fetch_akun_keuangan_by_email<'a>(&'a self, email: &'a str) -> BoxFut<'a, Vec<Value>> {
        Box::pin(async move {
            sqlx::query(&format!("SELECT {AKUN_COLS},{LC_COLS} FROM AKUNKEUANGAN WHERE ID_USER IN \
                (SELECT u.ID FROM USERS u WHERE u.EMAIL=$1 AND u.ident_master IS NULL) AND IDENT_MASTER IS NULL AND ident_revisionstate IS DISTINCT FROM 6 ORDER BY ID"))
                .bind(email).fetch_all(&self.pool).await?.iter().map(|row| akun_from_row(row,true)).collect()
        })
    }
    fn fetch_akun_by_id<'a>(&'a self, id: i64) -> BoxFut<'a, Option<Value>> {
        Box::pin(async move { load_akun_value(&mut *self.pool.acquire().await?, id).await })
    }
    fn create_akun_keuangan<'a>(
        &'a self,
        req: AkunKeuanganRequest,
        email: &'a str,
    ) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let value = save_account(&mut tx, req, email, true).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn update_akun_keuangan<'a>(&'a self, req: AkunKeuanganRequest) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let value = save_account(&mut tx, req, "", false).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn fetch_categories<'a>(&'a self, id_akun: i64, email: &'a str) -> BoxFut<'a, Vec<Value>> {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await?;
            let rows = sqlx::query(&format!("SELECT {CATEGORY_COLS} FROM CATEGORY c WHERE c.archived_at IS NULL AND c.ID_AKUNTRANSAKSI=$1 \
                AND EXISTS(SELECT 1 FROM AKUNKEUANGAN ak,USERS u WHERE u.ID=ak.ID_USER AND u.ident_master IS NULL AND ak.ident_revisionstate IS DISTINCT FROM 6 AND ak.ID=$1 AND u.EMAIL=$2) ORDER BY c.CREATEDDATE DESC"))
                .bind(id_akun).bind(email).fetch_all(&mut *conn).await?;
            let account = if rows.is_empty() {
                None
            } else {
                load_akun_value(&mut conn, id_akun).await?
            };
            rows.iter()
                .map(|row| category_from_row(row, account.clone()))
                .collect()
        })
    }
    fn fetch_category_detail<'a>(
        &'a self,
        id_akun: i64,
        id_c: i64,
        email: &'a str,
    ) -> BoxFut<'a, Option<Value>> {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await?;
            let Some(row) = sqlx::query(&format!("SELECT {CATEGORY_COLS} FROM CATEGORY c WHERE c.archived_at IS NULL AND c.ID=$1 AND c.ID_AKUNTRANSAKSI=$2 \
                AND EXISTS(SELECT 1 FROM AKUNKEUANGAN ak,USERS u WHERE u.ID=ak.ID_USER AND u.ident_master IS NULL AND ak.ident_revisionstate IS DISTINCT FROM 6 AND ak.ID=$2 AND u.EMAIL=$3)"))
                .bind(id_c).bind(id_akun).bind(email).fetch_optional(&mut *conn).await? else { return Ok(None); };
            Ok(Some(category_from_row(
                &row,
                load_akun_value(&mut conn, id_akun).await?,
            )?))
        })
    }
    fn create_category<'a>(&'a self, req: CategoryRequest) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let value = save_category(&mut tx, req, true).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn update_category<'a>(&'a self, req: CategoryRequest) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let value = save_category(&mut tx, req, false).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn fetch_transaksi_by_akun<'a>(
        &'a self,
        id_akun: i64,
        email: &'a str,
    ) -> BoxFut<'a, Vec<Value>> {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await?;
            let list = load_transaction_list(&mut conn, id_akun, email).await?;
            drop(conn);
            tokio::task::spawn_blocking(move || list.into_values()).await?
        })
    }
    fn fetch_transaksi_list_json<'a>(&'a self, id_akun: i64, email: &'a str) -> BoxFut<'a, Vec<u8>> {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await?;
            let list = load_transaction_list(&mut conn, id_akun, email).await?;
            drop(conn); // CPU encoding must not hold a DB connection.
            tokio::task::spawn_blocking(move || list.into_json_bytes(id_akun, Default::default())).await?
        })
    }
    fn query_transaksi_list_json<'a>(&'a self, id_akun: i64, email: &'a str, query: &'a ListQuery) -> BoxFut<'a, Vec<u8>> {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await?;
            let (list, extra) = query_transaction_list(&mut conn, id_akun, email, query).await?;
            drop(conn);
            tokio::task::spawn_blocking(move || list.into_json_bytes(id_akun, extra)).await?
        })
    }
    fn transaction_report<'a>(&'a self, id_akun: i64, email: &'a str, query: &'a ListQuery) -> BoxFut<'a, Value> {
        Box::pin(async move {
            // One snapshot, so totals, categories and chart points agree.
            let mut tx = self.pool.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY").await?;
            let value = report::load(&mut tx, id_akun, email, query).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn transaction_overview<'a>(&'a self, id_akun: i64, email: &'a str, query: &'a ListQuery) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let date = match &query.date_to { Some(day) => day.parse()?, None => crate::util::app_now().date() };
            let mut tx = self.pool.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY").await?;
            let value = report::overview(&mut tx, id_akun, email, date).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn budgets<'a>(&'a self, id_akun: i64, email: &'a str, query: &'a ListQuery) -> BoxFut<'a, Vec<Value>> {
        Box::pin(async move {
            let date = match &query.date_to { Some(day) => day.parse()?, None => crate::util::app_now().date() };
            let mut tx = self.pool.begin_with("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY").await?;
            let value = budget::list(&mut tx, id_akun, email, date).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn fetch_transaksi_detail<'a>(
        &'a self,
        id_akun: i64,
        id_tk: i64,
        email: &'a str,
    ) -> BoxFut<'a, Option<Value>> {
        Box::pin(async move {
            let mut conn = self.pool.acquire().await?;
            let Some(row) = sqlx::query(&format!("SELECT {TK_COLS},{TRANSFER_COL} FROM TRANSAKSIKEUANGAN tk WHERE tk.archived_at IS NULL AND tk.ID=$1 AND tk.ID_AKUNTRANSAKSI=$2 \
                AND EXISTS(SELECT 1 FROM AKUNKEUANGAN ak,USERS u WHERE u.ID=ak.ID_USER AND u.ident_master IS NULL AND ak.ident_revisionstate IS DISTINCT FROM 6 AND ak.IDENT_MASTER IS NULL AND ak.ID=$2 AND u.EMAIL=$3)"))
                .bind(id_tk).bind(id_akun).bind(email).fetch_optional(&mut *conn).await? else { return Ok(None); };
            Ok(Some(transaksi_from_row(
                &row,
                match sqlx::query_scalar::<_,i64>("SELECT c.id FROM transaksikeuangan t JOIN category c ON c.id=t.category_id
                    JOIN akunkeuangan a ON a.id=c.id_akuntransaksi JOIN users u ON u.id=a.id_user
                    WHERE t.id=$1 AND u.email=$2 AND u.ident_master IS NULL AND a.ident_master IS NULL
                    AND a.ident_revisionstate IS DISTINCT FROM 6 AND c.archived_at IS NULL")
                    .bind(id_tk).bind(email).fetch_optional(&mut *conn).await? {
                    Some(id) => load_category_value(&mut conn, id).await?,
                    None => None,
                },
            )?))
        })
    }
    fn create_transaksi<'a>(&'a self, req: TransaksiKeuanganRequest) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let value = save_transaksi(&mut tx, req, true).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn update_transaksi<'a>(&'a self, req: TransaksiKeuanganRequest) -> BoxFut<'a, Value> {
        Box::pin(async move {
            let mut tx = self.pool.begin().await?;
            let value = save_transaksi(&mut tx, req, false).await?;
            tx.commit().await?;
            Ok(value)
        })
    }
    fn fetch_transaksi_not_in_settlement_engine(&self) -> BoxFut<'_, Vec<Value>> {
        Box::pin(async move {
            let ids: Vec<i64> = sqlx::query_scalar("SELECT ID FROM TRANSAKSIKEUANGAN WHERE archived_at IS NULL AND INTERNALREFERENCE IS NOT NULL AND NOT EXISTS (SELECT FROM CSV_SETTLEMENTINSTRUCTION_AKUNKEUANGAN s WHERE s.INSTRUCTIONREFERENCE=TRANSAKSIKEUANGAN.INTERNALREFERENCE)")
                .fetch_all(&self.pool).await?;
            Ok(ids.into_iter().map(|id| json!({"id":id})).collect())
        })
    }
    fn fetch_event_entries<'a>(&'a self, event_id: &'a str) -> BoxFut<'a, Vec<Value>> {
        Box::pin(async move { audit::entries(&mut *self.pool.acquire().await?, event_id).await })
    }
    fn fetch_audit_events<'a>(&'a self, query: &'a crate::audit::EventQuery) -> BoxFut<'a, Vec<Value>> {
        Box::pin(async move { audit::events(&mut *self.pool.acquire().await?, query).await })
    }
    fn record_login<'a>(&'a self, email: &'a str, success: bool) -> BoxFut<'a, ()> {
        Box::pin(async move {
            // One statement writes the event and its entry, so no transaction is needed.
            let mut conn = self.pool.acquire().await?;
            audit::record_session(&mut conn, email, if success { audit::Session::Login } else { audit::Session::Refused }).await
        })
    }
}

#[cfg(test)]
mod tls_tests {
    use super::*;

    #[test]
    fn plaintext_fallback_is_reported_and_can_be_refused() {
        let options = |mode: &str| PgConnectOptions::from_str(&format!("postgres://user@db.example.test/app{mode}")).unwrap();
        for mode in ["?sslmode=disable", "?sslmode=allow", "?sslmode=prefer"] {
            assert!(!check_tls(&options(mode), None).unwrap(), "{mode}");
            assert!(check_tls(&options(mode), Some("true")).is_err(), "{mode}");
        }
        for mode in ["?sslmode=require", "?sslmode=verify-ca", "?sslmode=verify-full"] {
            assert!(check_tls(&options(mode), Some("true")).unwrap(), "{mode}");
        }
        assert!(check_tls(&options("?sslmode=require"), Some("yes")).is_err());
    }
}
