//! Requires an explicitly provided, disposable PostgreSQL test database.
//! Each test creates and removes only its own randomly named schema.
#![cfg(feature = "postgres")]

use akunkeuangan_service::{
    auth,
    db::{postgres_impl::PostgresRepo, Repository},
    models::*,
    router, security, AppState,
};
use axum::{
    body::Body,
    http::{header, Request, StatusCode},
    Router,
};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use sqlx::{postgres::PgConnectOptions, PgPool};
use std::{str::FromStr, sync::Arc};
use tower::ServiceExt;

struct TestDb {
    admin: PgPool,
    schema: String,
    options: PgConnectOptions,
}
impl TestDb {
    async fn new() -> Self {
        let url = std::env::var("TEST_DATABASE_URL")
            .expect("set TEST_DATABASE_URL to a disposable PostgreSQL database");
        let admin = PgPool::connect(&url).await.unwrap();
        let schema = format!("akun_test_{}", uuid::Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE SCHEMA {schema}"))
            .execute(&admin)
            .await
            .unwrap();
        let options = PgConnectOptions::from_str(&url)
            .unwrap()
            .options([("search_path", schema.as_str())]);
        Self {
            admin,
            schema,
            options,
        }
    }
    async fn repo(&self) -> PostgresRepo {
        PostgresRepo::connect_with_options(self.options.clone(), true)
            .await
            .unwrap()
    }
    async fn pool(&self) -> PgPool {
        PgPool::connect_with(self.options.clone()).await.unwrap()
    }
    async fn finish(self) {
        // Only a generated schema is removed; never drop the test database.
        sqlx::query(&format!("DROP SCHEMA {} CASCADE", self.schema))
            .execute(&self.admin)
            .await
            .unwrap();
        self.admin.close().await;
    }
}

/// Collect log lines written on this thread while the guard is alive. The second
/// dispatcher stops tracing from caching "disabled" for events that parallel tests
/// reach first on threads without a subscriber.
fn capture_logs() -> (Arc<std::sync::Mutex<Vec<u8>>>, (tracing::subscriber::DefaultGuard, tracing::Dispatch)) {
    #[derive(Clone)]
    struct Buffer(Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Buffer {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }
    let lines = Arc::new(std::sync::Mutex::new(Vec::new()));
    let writer = Buffer(lines.clone());
    let guard = tracing::subscriber::set_default(tracing_subscriber::fmt()
        .with_ansi(false).with_writer(move || writer.clone()).finish());
    let second = tracing::Dispatch::new(tracing_subscriber::fmt().with_writer(std::io::sink).finish());
    (lines, (guard, second))
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn database_errors_log_a_code_without_row_values() {
    let db = TestDb::new().await;
    let pool = db.pool().await;
    sqlx::query("CREATE TABLE probe(email TEXT CONSTRAINT probe_email_key UNIQUE)").execute(&pool).await.unwrap();
    let insert = "INSERT INTO probe VALUES('private@example.test')";
    sqlx::query(insert).execute(&pool).await.unwrap();
    let error = anyhow::Error::from(sqlx::query(insert).execute(&pool).await.unwrap_err()).context("saving");
    let (lines, guard) = capture_logs();
    akunkeuangan_service::api::errors::log_failure(&error);
    drop(guard);
    let text = String::from_utf8(lines.lock().unwrap().clone()).unwrap();
    assert!(text.contains("23505") && text.contains("probe_email_key"), "{text}");
    assert!(!text.contains("private@example.test"), "{text}");
    pool.close().await;
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn migrations_are_concurrent_repeatable_preserve_data_and_reject_checksum_changes() {
    let db = TestDb::new().await;
    assert!(
        PostgresRepo::connect_with_options(db.options.clone(), false)
            .await
            .is_err()
    );
    let pool = db.pool().await;
    sqlx::query("CREATE TABLE systemprop(propname TEXT PRIMARY KEY,propvalue TEXT)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO systemprop VALUES('is.test','true'),('existing','keep me')")
        .execute(&pool)
        .await
        .unwrap();
    let (first, second) = tokio::join!(db.repo(), db.repo());
    assert!(first.get_system_prop_bool("is.test").await.unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, String>(
            "SELECT propvalue FROM systemprop WHERE propname='existing'"
        )
        .fetch_one(&pool)
        .await
        .unwrap(),
        "keep me"
    );
    let (a, b) = tokio::join!(
        first.bootstrap_user("admin@example.test", "initial"),
        second.bootstrap_user("admin@example.test", "initial")
    );
    assert_ne!(a.unwrap(), b.unwrap());
    let initial = first.fetch_all_users().await.unwrap();
    assert_eq!(initial.len(), 1);
    assert!(!second
        .bootstrap_user("admin@example.test", "replacement")
        .await
        .unwrap());
    let third = db.repo().await;
    assert_eq!(third.fetch_all_users().await.unwrap(), initial);
    assert!(third
        .authenticate_user_v2("admin@example.test", "initial")
        .await
        .unwrap());
    assert!(!third
        .authenticate_user_v2("admin@example.test", "replacement")
        .await
        .unwrap());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM _sqlx_migrations WHERE success")
            .fetch_one(&pool)
            .await
            .unwrap(),
        7
    );
    sqlx::query("UPDATE _sqlx_migrations SET checksum=decode('00','hex')")
        .execute(&pool)
        .await
        .unwrap();
    assert!(PostgresRepo::connect_with_options(db.options.clone(), true)
        .await
        .is_err());
    pool.close().await;
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn password_hashing_does_not_hold_pool_connections() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    repo.bootstrap_user("admin@example.test", "initial-password").await.unwrap();
    let id = repo.resolve_actor_ident("admin@example.test").await.unwrap().unwrap();
    for create in [false, true] {
        let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let changes: Vec<_> = (0..24).map(|n| {
            let (repo, done) = (repo.clone(), done.clone());
            tokio::spawn(async move {
                if !create {
                    repo.change_password(id, "replacement-password").await.unwrap();
                } else {
                    repo.create_user_model(new_user(&format!("user{n}@example.test"))).await.unwrap();
                }
                done.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            })
        }).collect();
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        // The pool has 15 connections. Hashing inside the transaction made this read
        // wait behind every change that was already queued.
        repo.fetch_user_by_id(id).await.unwrap().unwrap();
        let finished = done.load(std::sync::atomic::Ordering::SeqCst);
        assert!(finished < 8, "read waited for {finished} password hashes");
        for change in changes { change.await.unwrap(); }
    }
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn failed_schema_migration_rolls_back_without_replacing_existing_tables() {
    let db = TestDb::new().await;
    let pool = db.pool().await;
    sqlx::query("CREATE TABLE users(id BIGINT PRIMARY KEY)")
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users VALUES(99)")
        .execute(&pool)
        .await
        .unwrap();
    assert!(PostgresRepo::connect_with_options(db.options.clone(), true)
        .await
        .is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT id FROM users")
            .fetch_one(&pool)
            .await
            .unwrap(),
        99
    );
    assert_eq!(
        sqlx::query_scalar::<_, Option<String>>("SELECT to_regclass('activationtype')::text")
            .fetch_one(&pool)
            .await
            .unwrap(),
        None
    );
    pool.close().await;
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn a_renamed_first_administrator_is_not_bootstrapped_again() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    assert!(repo.bootstrap_user("first@example.test", "initial-password").await.unwrap());
    let id = repo.resolve_actor_ident("first@example.test").await.unwrap().unwrap();
    let request: UsersRequest = serde_json::from_value(json!({"name":"Admin","email":"renamed@example.test","username":"renamed","password":"replacement-password",
        "lifecycleEntity":{"identEntity":id,"activationType":{"identActivationType":1}}})).unwrap();
    repo.update_user(request).await.unwrap();
    assert!(!repo.bootstrap_user("first@example.test", "initial-password").await.unwrap());
    assert!(!repo.authenticate_user_v2("first@example.test", "initial-password").await.unwrap());
    // An operator can still add an administrator under a new address.
    assert!(repo.bootstrap_user("recovery@example.test", "initial-password").await.unwrap());
    drop(repo);
    db.finish().await;
}

fn new_user(email: &str) -> UsersRequest {
    serde_json::from_value(json!({"name":"User","email":email,"username":email,"password":"initial-password",
        "lifecycleEntity":{"activationType":{"identActivationType":1}}})).unwrap()
}

fn account(name: &str, owner: i64, id: i64, activation: i64) -> AkunKeuanganRequest {
    AkunKeuanganRequest {
        name: Some(name.into()),
        account_type: Some(1),
        actor_ident: Some(owner),
        // Top-level ident is intentionally unrelated: the lifecycle identity wins.
        ident: 999999,
        lifecycle_entity: Some(json!({"identEntity":id,"identActivationType":activation})),
        ..Default::default()
    }
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn oversized_text_is_rejected_before_it_is_repeated_in_lists() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    repo.bootstrap_user("owner@example.test", "initial-password").await.unwrap();
    let owner = repo.resolve_actor_ident("owner@example.test").await.unwrap().unwrap();
    let limit = "é".repeat(4_000);
    let created = repo.create_akun_keuangan(account(&limit, owner, 0, 1), "owner@example.test").await.unwrap();
    assert_eq!(created["name"], limit.as_str());
    let long = format!("{limit}x");
    let mut request = account("Account", owner, 0, 1);
    request.description = Some(long.clone());
    let invalid = |error: anyhow::Error| matches!(error.downcast_ref(), Some(akunkeuangan_service::db::finance::Rejected::Invalid));
    assert!(invalid(repo.create_akun_keuangan(request, "owner@example.test").await.unwrap_err()));
    let id = created["id"].as_i64().unwrap();
    let category: CategoryRequest = serde_json::from_value(json!({"category_name":long,"category_type":1,"akunKeuangan":{"id":id}})).unwrap();
    assert!(invalid(repo.create_category(category).await.unwrap_err()));
    for field in ["name", "description", "externalreference"] {
        let transaction: TransaksiKeuanganRequest = serde_json::from_value(json!({"idAkunKeuangan":id,"jenis":1,"nominal":1,(field):long})).unwrap();
        assert!(invalid(repo.create_transaksi(transaction).await.unwrap_err()), "{field}");
    }
    drop(repo);
    db.finish().await;
}

/// The benchmark owns a disposable schema and uses synthetic data only.
/// BENCH_TRANSACTION_COUNT allows a small before/after comparison; default is
/// the real 100k-row workload, never a production database.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn large_transaction_list_preserves_complete_legacy_response() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    let pool = db.pool().await;
    repo.bootstrap_user("list@example.test", "isolated").await.unwrap();
    let owner = repo.resolve_actor_ident("list@example.test").await.unwrap().unwrap();
    let account_value = repo.create_akun_keuangan(account("list", owner, 0, 1), "list@example.test").await.unwrap();
    let account_id = account_value["id"].as_i64().unwrap();
    // Related categories can point to another account. The response must use
    // that account, not replace it with the transaction's account.
    let related = repo.create_akun_keuangan(account("related", owner, 0, 1), "list@example.test").await.unwrap();
    let related_id = related["id"].as_i64().unwrap();
    sqlx::query("INSERT INTO category(id,category_name,category_type,id_akuntransaksi,createddate) SELECT n,'category '||n,1,CASE WHEN n%2=0 THEN $1 ELSE $2 END,TIMESTAMP '2026-10-15 01:38:00.822745' FROM generate_series(1,20) n")
        .bind(account_id).bind(related_id).execute(&pool).await.unwrap();
    let count = std::env::var("BENCH_TRANSACTION_COUNT").ok().map(|v|v.parse::<i64>().unwrap()).unwrap_or(100_000);
    assert!(count >= 30);
    sqlx::query("INSERT INTO transaksikeuangan(id,name,description,id_akuntransaksi,category_id,jenis,nominal,createddate,updateddate,transaksi_date,externalreference,internalreference) SELECT n,'unicode 雪 / '||n,E'quote \" slash \\ newline\\n', $1, CASE WHEN n%3=0 THEN NULL ELSE 1+n%20 END,1,12345678901234567890.123456789,TIMESTAMP '2026-10-15 07:00:00',NULL,TIMESTAMP '2026-10-15 12:00:00'+n*INTERVAL '1 second',NULL,'REF-'||n FROM generate_series(1,$2) n")
        .bind(account_id).bind(count).execute(&pool).await.unwrap();
    sqlx::query("ANALYZE transaksikeuangan").execute(&pool).await.unwrap();
    let start = std::time::Instant::now();
    let bytes = repo.fetch_transaksi_list_json(account_id, "list@example.test").await.unwrap();
    let elapsed = start.elapsed();
    #[derive(serde::Deserialize)]
    struct Envelope {
        #[serde(rename="IdAkun")]
        account: i64,
        data: Vec<Summary>,
    }
    #[derive(serde::Deserialize)]
    struct Summary { id: i64, nominal: serde_json::Number }
    let response: Envelope = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(response.account, account_id);
    assert_eq!(response.data.len(), count as usize); // No hidden limit/pagination.
    assert_eq!(response.data.first().unwrap().id, count);
    assert_eq!(response.data.last().unwrap().id, 1);
    assert!(response.data.windows(2).all(|w| w[0].id > w[1].id));
    assert!(response.data.iter().all(|v| v.nominal.to_string()=="12345678901234567890.123456789"));
    println!("transaction_list rows={count} bytes={} elapsed_ms={}", bytes.len(), elapsed.as_millis());
    let app = router(Arc::new(AppState {repo:repo.clone(),security_key:auth::SecurityKey::Test}));
    let http_start = std::time::Instant::now();
    let compressed = app.clone().oneshot(Request::builder().uri(format!("/api/v1/transaksikeuangan/lists?idAkun={account_id}"))
        .header(header::AUTHORIZATION, format!("Bearer {}", signed(&repo,"list@example.test").await))
        .header(header::ACCEPT_ENCODING,"gzip").body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(compressed.status(), StatusCode::OK);
    assert_eq!(compressed.headers()[header::CONTENT_ENCODING], "gzip");
    let compressed = compressed.into_body().collect().await.unwrap().to_bytes();
    let http_elapsed = http_start.elapsed();
    use std::io::Read;
    let mut decoded = Vec::new();
    flate2::read::GzDecoder::new(compressed.as_ref()).read_to_end(&mut decoded).unwrap();
    assert_eq!(decoded, bytes); // Same entire JSON, including field order/nulls.
    for query in ["limit=25", "search=99999&limit=25", "date_from=2026-10-15&date_to=2026-10-15&limit=25", "limit=25&page=4000"] {
        let params = query.split('&').map(|p| p.split_once('=').unwrap()).map(|(k, v)| (k.into(), v.into())).collect();
        let parsed = akunkeuangan_service::db::list_query::ListQuery::parse(
            akunkeuangan_service::db::list_query::List::Transactions, &params).unwrap().unwrap();
        let start = std::time::Instant::now();
        let page = repo.query_transaksi_list_json(account_id, "list@example.test", &parsed).await.unwrap();
        println!("transaction_page rows={count} {query} bytes={} elapsed_ms={}", page.len(), start.elapsed().as_millis());
        assert!(page.len() < 100_000, "a page must not carry the whole list");
    }
    let start = std::time::Instant::now();
    assert_eq!(repo.fetch_akun_keuangan_by_email("list@example.test").await.unwrap().len(), 2);
    println!("account_balances rows={count} elapsed_ms={}", start.elapsed().as_millis());
    let start = std::time::Instant::now();
    let query = akunkeuangan_service::db::list_query::ListQuery::parse_report(&Default::default()).unwrap();
    let report = repo.transaction_report(account_id, "list@example.test", &query).await.unwrap();
    assert_eq!(report["count"], count);
    println!("transaction_report rows={count} bytes={} elapsed_ms={}", report.to_string().len(), start.elapsed().as_millis());
    println!("transaction_http_gzip rows={count} wire_bytes={} elapsed_ms={}", compressed.len(), http_elapsed.as_millis());
    drop(decoded);
    drop(response);
    drop(bytes);

    // Compare every byte for a small fixture against the old full Value tree,
    // and check nested/null categories against independent detail reads.
    sqlx::query("DELETE FROM transaksikeuangan WHERE id>30").execute(&pool).await.unwrap();
    let legacy = repo.fetch_transaksi_by_akun(account_id, "list@example.test").await.unwrap();
    let encoded = repo.fetch_transaksi_list_json(account_id, "list@example.test").await.unwrap();
    assert_eq!(encoded, serde_json::to_vec(&json!({"data":legacy,"IdAkun":account_id})).unwrap());
    let response = app.clone().oneshot(Request::builder().uri(format!("/api/v1/transaksikeuangan/lists?idAkun={account_id}"))
        .header(header::AUTHORIZATION, format!("Bearer {}", signed(&repo,"list@example.test").await)).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    assert!(!response.headers().contains_key(header::CONTENT_ENCODING));
    assert_eq!(response.into_body().collect().await.unwrap().to_bytes().as_ref(), encoded.as_slice());
    let response = app.oneshot(Request::builder().uri(format!("/api/v1/transaksikeuangan/lists?idAkun={account_id}"))
        .header(header::AUTHORIZATION, format!("Bearer {}", signed(&repo,"list@example.test").await))
        .header(header::ACCEPT_ENCODING,"gzip;q=0").body(Body::empty()).unwrap()).await.unwrap();
    assert!(!response.headers().contains_key(header::CONTENT_ENCODING));
    assert_eq!(response.into_body().collect().await.unwrap().to_bytes().as_ref(), encoded.as_slice());
    for transaction in &legacy {
        let detail = repo.fetch_transaksi_detail(account_id, transaction["id"].as_i64().unwrap(), "list@example.test").await.unwrap().unwrap();
        assert_eq!(transaction, &detail);
        if !transaction["category"].is_null() {
            let category_id = transaction["category"]["id"].as_i64().unwrap();
            assert_eq!(transaction["category"]["akunKeuangan"]["id"], if category_id%2==0 {account_id} else {related_id});
        }
    }
    assert_eq!(repo.fetch_transaksi_list_json(account_id, "stranger@example.test").await.unwrap(), serde_json::to_vec(&json!({"data":[],"IdAkun":account_id})).unwrap());
    // Changing category/account data must be visible immediately (no cache
    // shared across requests), even for historical rows with no activation.
    sqlx::query("UPDATE category SET category_name='updated' WHERE id=1").execute(&pool).await.unwrap();
    let updated: Value = serde_json::from_slice(&repo.fetch_transaksi_list_json(account_id, "list@example.test").await.unwrap()).unwrap();
    assert!(updated["data"].as_array().unwrap().iter().filter(|v|v["category"]["id"]==1).all(|v|v["category"]["category_name"]=="updated"));
    sqlx::query("UPDATE akunkeuangan SET ident_activationtype=NULL WHERE id=$1").bind(related_id).execute(&pool).await.unwrap();
    assert!(repo.fetch_transaksi_list_json(account_id, "list@example.test").await.is_ok());
    pool.close().await;
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn editing_a_past_revision_does_not_restore_its_password() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    repo.bootstrap_user("member@example.test", "first-password").await.unwrap();
    let id = repo.resolve_actor_ident("member@example.test").await.unwrap().unwrap();
    let past = repo.fetch_user_by_id(id).await.unwrap().unwrap()["identRevision"].as_i64().unwrap();
    repo.change_password(id, "second-password").await.unwrap();
    let edit = |target: i64, activation: i64| serde_json::from_value::<UsersRequest>(json!({"name":"Member","email":"member@example.test",
        "username":"member","lifecycleEntity":{"identEntity":target,"activationType":{"identActivationType":activation}}})).unwrap();
    repo.update_user(edit(id, 5)).await.unwrap();
    repo.update_user(edit(past, 5)).await.unwrap();
    repo.update_user(edit(id, 1)).await.unwrap();
    assert!(repo.authenticate_user_v2("member@example.test", "second-password").await.unwrap());
    assert!(!repo.authenticate_user_v2("member@example.test", "first-password").await.unwrap());
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn postgres_lifecycle_relations_precision_passwords_and_rollback() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    let pool = db.pool().await;
    repo.bootstrap_user("owner@example.test", "initial")
        .await
        .unwrap();
    let owner = repo
        .resolve_actor_ident("owner@example.test")
        .await
        .unwrap()
        .unwrap();
    let created = repo
        .create_akun_keuangan(account("first", owner, 0, 1), "owner@example.test")
        .await
        .unwrap();
    let master = created["id"].as_i64().unwrap();
    let old_revision = created["identRevision"].as_i64().unwrap();
    assert_eq!(created["identActivationType"], 0);
    let fetched = repo.fetch_akun_by_id(master).await.unwrap().unwrap();
    assert_eq!(fetched["identActivationType"], 1);
    assert_eq!(
        repo.fetch_akun_by_id(old_revision).await.unwrap().unwrap()["identMaster"],
        master
    );
    let updated = repo
        .update_akun_keuangan(account("suspended", owner, master, 4))
        .await
        .unwrap();
    assert_eq!(updated["id"], master);
    assert_eq!(updated["activationType"]["suspended"], true);
    assert_ne!(updated["identRevision"], old_revision);
    assert!(
        repo.fetch_akun_by_id(old_revision).await.unwrap().unwrap()["revisionEffectiveTo"]
            .is_string()
    );
    assert_eq!(updated["accountNumber"], created["accountNumber"]);

    let second = repo
        .create_akun_keuangan(account("second", owner, 0, 1), "owner@example.test")
        .await
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let cat = repo
        .create_category(
            serde_json::from_value(
                json!({"category_name":"income","category_type":1,"akunKeuangan":{"id":master}}),
            )
            .unwrap(),
        )
        .await
        .unwrap();
    let cat_id = cat["id"].as_i64().unwrap();
    assert!(cat["akunKeuangan"]["name"].is_null()); // transient relation stub on create
    assert_eq!(
        repo.fetch_category_detail(master, cat_id, "owner@example.test")
            .await
            .unwrap()
            .unwrap()["akunKeuangan"]["name"],
        "suspended"
    );
    assert!(repo
        .fetch_categories(master, "someone-else@example.test")
        .await
        .unwrap()
        .is_empty());
    assert!(repo
        .fetch_category_detail(master, cat_id, "someone-else@example.test")
        .await
        .unwrap()
        .is_none());
    let original_created = cat["createdDate"].clone();
    repo.update_category(
        serde_json::from_value(
            json!({"id":cat_id,"category_name":"moved","akunKeuangan":{"id":second}}),
        )
        .unwrap(),
    )
    .await
    .unwrap();
    assert!(repo
        .fetch_category_detail(master, cat_id, "owner@example.test")
        .await
        .unwrap()
        .is_none());
    assert_eq!(
        repo.fetch_category_detail(second, cat_id, "owner@example.test")
            .await
            .unwrap()
            .unwrap()["createdDate"],
        original_created
    );

    let amount = "123456789012345678901234567890.123456789";
    let mut request: TransaksiKeuanganRequest = serde_json::from_str(&format!(r#"{{"name":"amount","idAkunKeuangan":{second},"category":{{"id":{cat_id}}},"nominal":{amount},"jenis":1,"transactionDate":"2026-10-18T12:00:00","externalreference":"external"}}"#)).unwrap();
    let transaction = repo.create_transaksi(request.clone()).await.unwrap();
    let tk_id = transaction["id"].as_i64().unwrap();
    let detail = repo
        .fetch_transaksi_detail(second, tk_id, "owner@example.test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(detail["nominal"].to_string(), amount);
    assert_eq!(detail["transactionDate"], "2026-10-18T12:00:00");
    assert_eq!(detail["category"]["akunKeuangan"]["id"], second);
    assert!(repo
        .fetch_transaksi_detail(second, tk_id, "someone-else@example.test")
        .await
        .unwrap()
        .is_none());
    request.id = tk_id;
    request.name = Some("changed".into());
    request.id_akun_keuangan = Some(master);
    request.category = None;
    request.externalreference = Some("must stay external".into());
    let changed = repo.update_transaksi(request).await.unwrap();
    assert!(changed["category"].is_null());
    assert_eq!(
        changed["internalreference"],
        transaction["internalreference"]
    );
    assert_eq!(changed["externalreference"], "external");
    assert!(repo
        .fetch_transaksi_by_akun(second, "owner@example.test")
        .await
        .unwrap()
        .is_empty());
    assert_eq!(
        repo.fetch_transaksi_by_akun(master, "owner@example.test")
            .await
            .unwrap()
            .len(),
        1
    );

    // Invalid relationship rejects the whole write; the prior row is intact.
    let failed: TransaksiKeuanganRequest = serde_json::from_value(
        json!({"id":tk_id,"name":"should rollback","category":{"id":9223372036854770000_i64}}),
    )
    .unwrap();
    assert!(repo.update_transaksi(failed).await.is_err());
    assert_eq!(
        repo.fetch_transaksi_detail(master, tk_id, "owner@example.test")
            .await
            .unwrap()
            .unwrap()["name"],
        "changed"
    );
    let before: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM akunkeuangan")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(repo
        .create_akun_keuangan(account("bad actor", 9223372036854770000, 0, 1), "")
        .await
        .is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM akunkeuangan")
            .fetch_one(&pool)
            .await
            .unwrap(),
        before
    );

    // An update addressed to a revision retains that revision's ID.
    let revision = repo.fetch_all_users().await.unwrap()[0]["identRevision"]
        .as_i64()
        .unwrap();
    let req: UsersRequest = serde_json::from_value(json!({"name":"changed owner","email":"owner@example.test","username":"owner@example.test","password":"revision-password", "lifecycleEntity":{"identEntity":revision,"activationType":{"identActivationType":1}}})).unwrap();
    assert_eq!(repo.update_user(req).await.unwrap()["id"], revision);
    assert!(repo
        .authenticate_user_v2("owner@example.test", "initial")
        .await
        .unwrap());
    // A password change must work with the plaintext password on both login paths.
    repo.change_password(owner, "new-password").await.unwrap();
    assert!(repo
        .authenticate_user_v2("owner@example.test", "new-password")
        .await
        .unwrap());
    assert!(!repo
        .authenticate_user_v2(
            "owner@example.test",
            &auth::hash_password_sha1("new-password")
        )
        .await
        .unwrap());
    assert!(repo
        .authenticate_user_by_email("owner@example.test", "new-password")
        .await
        .unwrap());
    assert!(repo.delete_user(owner).await.is_err());
    let (encoded, legacy, salt): (String, Option<String>, Option<String>) =
        sqlx::query_as("SELECT pwd,password,salt FROM users WHERE id=$1")
            .bind(owner).fetch_one(&pool).await.unwrap();
    assert!(encoded.starts_with("$argon2id$"));
    assert!(legacy.is_none() && salt.is_none());
    assert!(!repo.authenticate_user_v2("owner@example.test", "initial").await.unwrap());
    // Pending Ready revisions can be soft-deleted, effective revisions cannot.
    sqlx::query(
        "UPDATE users SET revision_effective_from=NULL,revision_effective_to=NULL WHERE id=$1",
    )
    .bind(revision)
    .execute(&pool)
    .await
    .unwrap();
    assert!(repo.delete_user(revision).await.unwrap());
    assert_eq!(
        repo.fetch_user_by_id(revision).await.unwrap().unwrap()["revisionState"]["deleted"],
        true
    );
    pool.close().await;
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn a_blocked_statement_releases_its_connection() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    let pool = db.pool().await;
    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE users IN ACCESS EXCLUSIVE MODE").execute(&mut *blocker).await.unwrap();
    // The limit is 30 seconds. Both pooled connections and the one that ran the
    // migrations must have it.
    let blocked = both_time_out(&repo).await;
    assert!(blocked, "statements must stop instead of waiting for the lock");
    blocker.rollback().await.unwrap();
    assert!(repo.fetch_all_users().await.unwrap().is_empty());
    pool.close().await;
    drop(repo);
    db.finish().await;
}
async fn both_time_out(repo: &PostgresRepo) -> bool {
    let limit = std::time::Duration::from_secs(45);
    let (a, b) = tokio::join!(
        tokio::time::timeout(limit, repo.fetch_all_users()),
        tokio::time::timeout(limit, repo.session_version("nobody@example.test"))
    );
    matches!((a, b), (Ok(Err(_)), Ok(Err(_))))
}

async fn send(
    app: &Router,
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &str,
    media: &str,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header(header::CONTENT_TYPE, media);
    if let Some(token) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
    }
    let response = app
        .clone()
        .oneshot(req.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let data = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&data).unwrap_or(Value::Null))
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn unusable_text_is_a_client_error() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    repo.bootstrap_user("owner@example.test", "initial-password").await.unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    for path in ["/api/v1/user/login", "/api/v1/user/loginv2"] {
        let (status, body) = send(&app, "POST", path, None, "email=owner%00%40example.test&password=x", "application/x-www-form-urlencoded").await;
        assert_eq!((status, &body["status"]), (StatusCode::BAD_REQUEST, &json!(400)), "{path}");
    }
    repo.grant_security_admin("owner@example.test").await.unwrap();
    let token = signed(&repo, "owner@example.test").await;
    assert_eq!(send(&app, "GET", "/event/evententries?eventId=a%00b", Some(&token), "", "application/json").await.0, StatusCode::BAD_REQUEST);
    let body = r#"{"name":"a\u0000b","accountType":1,"lifecycleEntity":{"identActivationType":1}}"#;
    assert_eq!(send(&app, "POST", "/api/v1/akunkeuangan", Some(&token), body, "application/json").await.0, StatusCode::BAD_REQUEST);
    drop(app);
    drop(repo);
    db.finish().await;
}

/// SQL filters must select, order, count and total exactly what filtering the
/// complete legacy response would, including dates shown in the response.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn transaction_queries_match_the_complete_list_and_stay_private() {
    use akunkeuangan_service::db::list_query::{List, ListQuery};
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    let pool = db.pool().await;
    let email = "query@example.test";
    for user in [email, "stranger@example.test"] { repo.bootstrap_user(user, "isolated-secret").await.unwrap(); }
    let owner = repo.resolve_actor_ident(email).await.unwrap().unwrap();
    let account_id = repo.create_akun_keuangan(account("query", owner, 0, 1), email).await.unwrap()["id"].as_i64().unwrap();
    sqlx::query("INSERT INTO category(id,category_name,category_type,id_akuntransaksi,createddate,archived_at) VALUES
        (1,'Kuliner',2,$1,now(),NULL),(2,'Gaji',1,$1,now(),NULL),(3,'Arsip',2,$1,now(),now())").bind(account_id).execute(&pool).await.unwrap();
    // Hourly rows cross midnight in both UTC and Jakarta time.
    sqlx::query("INSERT INTO transaksikeuangan(id,name,description,id_akuntransaksi,category_id,jenis,nominal,transaksi_date,externalreference,archived_at)
        SELECT n,CASE WHEN n%7=0 THEN NULL WHEN n%2=0 THEN 'Belanja 100%_'||n ELSE 'belanja '||n END,CASE WHEN n%5=0 THEN 'O''Brien [IFINBANK:'||n||']' END,$1,
        CASE WHEN n%4=0 THEN NULL ELSE n%4 END,1+n%2,CASE WHEN n%11=0 THEN NULL ELSE n%9+0.10 END,
        CASE WHEN n%13=0 THEN NULL ELSE TIMESTAMP '2026-10-30 00:00:00'+n*INTERVAL '1 hour' END,'EXT-'||n,CASE WHEN n=50 THEN now() END
        FROM generate_series(1,120) n").bind(account_id).execute(&pool).await.unwrap();
    let all = repo.fetch_transaksi_by_akun(account_id, email).await.unwrap();
    assert_eq!(all.len(), 119);

    for query in [
        "page=1", "page=2&limit=50", "page=9&limit=50", "limit=4", "sort_order=asc", "sort_order=asc&page=2&limit=7",
        "jenis=1", "jenis=2&limit=10", "category_id=1", "category_id=999&limit=3",
        "date_from=2026-10-31&date_to=2026-10-31", "date_from=2026-11-01", "date_to=2026-10-30&limit=5",
        "search=BELANJA", "search=100%25_", "search=o'brien", "search=%5BIFINBANK:5%5D", "search=kuliner&limit=5", "search=arsip",
        "search=EXT-11", "search=3.1", "search='; DROP TABLE users;--",
        "sort_by=nominal", "sort_by=nominal&sort_order=desc&page=2&limit=20", "sort_by=name&page=2", "sort_by=name&sort_order=desc",
        "search=belanja&jenis=2&category_id=1&date_from=2026-10-30&date_to=2026-11-02&sort_by=nominal&page=1&limit=3",
    ] {
        let params = query.split('&').map(|pair| pair.split_once('=').unwrap())
            .map(|(k, v)| (k.to_string(), v.replace("%25", "%").replace("%5B", "[").replace("%5D", "]"))).collect();
        let parsed = ListQuery::parse(List::Transactions, &params).unwrap().unwrap();
        let expected = parsed.apply(all.clone()).unwrap();
        let actual: Value = serde_json::from_slice(&repo.query_transaksi_list_json(account_id, email, &parsed).await.unwrap()).unwrap();
        let ids = |rows: &[Value]| rows.iter().map(|r| r["id"].as_i64().unwrap()).collect::<Vec<_>>();
        assert_eq!(ids(actual["data"].as_array().unwrap()), ids(&expected.rows), "{query}");
        assert_eq!(actual["data"], json!(expected.rows), "{query}");
        assert_eq!(actual.get("pagination"), expected.extra.get("pagination"), "{query}");
        for side in ["income", "expense"] {
            let amount = |v: Option<&Value>| v.map(|v| v[side].to_string().parse::<rust_decimal::Decimal>().unwrap());
            assert_eq!(amount(actual.get("summary")), amount(expected.extra.get("summary")), "{query}");
        }
        let foreign: Value = serde_json::from_slice(&repo.query_transaksi_list_json(account_id, "stranger@example.test", &parsed).await.unwrap()).unwrap();
        assert_eq!(foreign["data"], json!([]), "{query}");
        if let Some(pagination) = foreign.get("pagination") {
            assert_eq!(pagination["total"], 0);
            assert_eq!(foreign["summary"], json!({"income": 0, "expense": 0}));
        }
    }

    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let token = signed(&repo, email).await;
    let get = |uri: String| {
        let (app, token) = (app.clone(), token.clone());
        async move {
            let response = app.oneshot(Request::builder().uri(uri).header(header::AUTHORIZATION, format!("Bearer {token}"))
                .body(Body::empty()).unwrap()).await.unwrap();
            (response.status(), response.into_body().collect().await.unwrap().to_bytes())
        }
    };
    let list = format!("/api/v1/transaksikeuangan/lists?idAkun={account_id}");
    let (status, body) = get(list.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, repo.fetch_transaksi_list_json(account_id, email).await.unwrap());
    let (status, body) = get(format!("{list}&search=100%25_&limit=1")).await;
    assert_eq!(status, StatusCode::OK);
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body.as_object().unwrap().keys().collect::<Vec<_>>(), ["data", "IdAkun", "pagination", "summary"]);
    assert_eq!(body["data"].as_array().unwrap().len(), 1);
    let (status, _) = get(format!("{list}&date_from=2026-13-01")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // User models keep their names at the top level and the ID in the lifecycle.
    repo.grant_security_admin(email).await.unwrap();
    let (status, body) = get("/api/v2/user?sort_by=id&sort_order=desc&limit=1".into()).await;
    assert_eq!(status, StatusCode::OK);
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["data"][0]["email"], "stranger@example.test");
    assert_eq!(body["pagination"]["total"], 2);
    let (_, body) = get("/api/v2/user?search=QUERY%40".into()).await;
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap().as_array().unwrap().len(), 1);
    pool.close().await;
    db.finish().await;
}

/// The balance follows every change to an account's transactions, and settled
/// legacy amounts that are already part of the stored balance count once.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn balances_follow_transactions_without_counting_settled_ones_twice() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    let pool = db.pool().await;
    let email = "balance@example.test";
    repo.bootstrap_user(email, "isolated-secret").await.unwrap();
    let owner = repo.resolve_actor_ident(email).await.unwrap().unwrap();
    let mut ids = Vec::new();
    for name in ["first", "second"] {
        let created = repo.create_akun_keuangan(account(name, owner, 0, 1), email).await.unwrap();
        assert_eq!(created["saldo"].to_string(), "0");
        ids.push(created["id"].as_i64().unwrap());
    }
    let (first, second) = (ids[0], ids[1]);
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let token = signed(&repo, email).await;
    let call = |method: &'static str, uri: String, body: Value| {
        let (app, token) = (app.clone(), token.clone());
        async move {
            let response = app.oneshot(Request::builder().method(method).uri(uri).header(header::AUTHORIZATION, format!("Bearer {token}"))
                .header(header::CONTENT_TYPE, "application/json")
                .body(if body.is_null() { Body::empty() } else { Body::from(body.to_string()) }).unwrap()).await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            serde_json::from_slice::<Value>(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
        }
    };
    let balances = || async {
        let list = call("GET", "/api/v1/akunkeuangan?limit=1".into(), Value::Null).await;
        let mut out = vec![list["summary"]["saldo"].to_string().parse::<f64>().unwrap()];
        for id in [first, second] {
            out.push(call("GET", format!("/api/v1/akunkeuangan/{id}"), Value::Null).await["saldo"].to_string().parse().unwrap());
        }
        out // total, first, second
    };
    let tk = "/api/v1/transaksikeuangan";
    let body = |id: i64, account: i64, jenis: i64, nominal: f64| json!({"id": id, "name": "t", "idAkunKeuangan": account,
        "jenis": jenis, "nominal": nominal, "transactionDate": "2026-12-01T08:00:00"});
    call("POST", tk.into(), body(0, first, 1, 1000.5)).await;
    let expense = call("POST", tk.into(), body(0, first, 2, 200.25)).await["id"].as_i64().unwrap();
    assert_eq!(balances().await, [800.25, 800.25, 0.0]);
    call("PUT", tk.into(), body(expense, first, 2, 300.0)).await;
    assert_eq!(balances().await, [700.5, 700.5, 0.0]);
    call("PUT", tk.into(), body(expense, second, 2, 300.0)).await;
    assert_eq!(balances().await, [700.5, 1000.5, -300.0]);
    call("DELETE", format!("{tk}/{expense}"), Value::Null).await;
    assert_eq!(balances().await, [1000.5, 1000.5, 0.0]);

    // Imported account: 5000 stored, of which one settled transaction is a part.
    sqlx::query("UPDATE akunkeuangan SET saldo=5000 WHERE id=$1").bind(second).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO transaksikeuangan(id_akuntransaksi,jenis,nominal,internalreference) VALUES($1,1,5000,'SETTLED'),($1,1,70,'PENDING'),($1,NULL,9,NULL)")
        .bind(second).execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO csv_settlementinstruction_akunkeuangan VALUES('SETTLED')").execute(&pool).await.unwrap();
    assert_eq!(balances().await, [6070.5, 1000.5, 5070.0]);

    // Editing the account must not write the computed balance back.
    let detail = call("GET", format!("/api/v1/akunkeuangan/{second}"), Value::Null).await;
    let updated = call("PUT", "/api/v1/akunkeuangan".into(), json!({"name": "renamed", "saldo": 1, "lifecycleEntity": {
        "identEntity": second, "identRevision": detail["identRevision"], "activationType": {"identActivationType": 1}}})).await;
    assert_eq!(updated["saldo"], 5070);
    let stored: String = sqlx::query_scalar("SELECT saldo::text FROM akunkeuangan WHERE id=$1").bind(second).fetch_one(&pool).await.unwrap();
    assert_eq!(stored, "5000");
    assert_eq!(balances().await, [6070.5, 1000.5, 5070.0]);
    let category = call("POST", "/api/v1/category".into(), json!({"category_name": "c", "category_type": 1, "akunKeuangan": {"id": second}})).await;
    assert!(category["id"].is_number());
    let categories = call("GET", format!("/api/v1/category/lists?idAkun={second}"), Value::Null).await;
    assert_eq!(categories["data"][0]["akunKeuangan"]["saldo"], 5070);
    pool.close().await;
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn rejected_amounts_leave_the_balance_unchanged() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    let pool = db.pool().await;
    let email = "amount@example.test";
    repo.bootstrap_user(email, "isolated-secret").await.unwrap();
    let owner = repo.resolve_actor_ident(email).await.unwrap().unwrap();
    let id = repo.create_akun_keuangan(account("amount", owner, 0, 1), email).await.unwrap()["id"].as_i64().unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let (token, tk, jm) = (signed(&repo, email).await, "/api/v1/transaksikeuangan", "application/json");
    let body = |tx: i64, nominal: Value| json!({"id":tx,"name":"tes","jenis":2,"nominal":nominal,
        "transactionDate":"2027-01-01T12:00:00","idAkunKeuangan":id,"category":null}).to_string();
    let saved = send(&app, "POST", tk, Some(&token), &body(0, json!(1000)), jm).await;
    assert_eq!(saved.0, StatusCode::OK);
    let tx = saved.1["id"].as_i64().unwrap();
    for (method, tx) in [("POST", 0), ("PUT", tx)] {
        for bad in [json!(-5000), json!(0), json!("-5000"), json!(-0.5)] {
            assert_eq!(send(&app, method, tk, Some(&token), &body(tx, bad.clone()), jm).await.0, StatusCode::BAD_REQUEST, "{method} {bad}");
        }
    }
    assert_eq!(figures(&app, &token, id).await.0, -1000.0);
    // A row stored before this rule can be corrected.
    sqlx::query("UPDATE transaksikeuangan SET nominal=-5000 WHERE id=$1").bind(tx).execute(&pool).await.unwrap();
    assert_eq!(send(&app, "PUT", tk, Some(&token), &body(tx, json!(-5000)), jm).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&app, "PUT", tk, Some(&token), &body(tx, json!(1000.5)), jm).await.0, StatusCode::OK);
    assert_eq!(figures(&app, &token, id).await.0, -1000.5);
    pool.close().await;
    db.finish().await;
}

/// Recalculate each report from the complete list, as the mobile client does.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn transaction_reports_match_the_complete_list() {
    use akunkeuangan_service::db::list_query::ListQuery;
    use rust_decimal::Decimal;
    use std::collections::BTreeMap;
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    let pool = db.pool().await;
    let email = "report@example.test";
    for user in [email, "stranger@example.test"] { repo.bootstrap_user(user, "isolated-secret").await.unwrap(); }
    let owner = repo.resolve_actor_ident(email).await.unwrap().unwrap();
    let account_id = repo.create_akun_keuangan(account("report", owner, 0, 1), email).await.unwrap()["id"].as_i64().unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let empty: Value = repo.transaction_report(account_id, email, &ListQuery::parse_report(&Default::default()).unwrap()).await.unwrap();
    assert_eq!((&empty["count"], &empty["buckets"], &empty["interval"], &empty["date_from"]), (&json!(0), &json!([]), &Value::Null, &Value::Null));
    sqlx::query("INSERT INTO category(id,category_name,category_type,id_akuntransaksi,createddate,archived_at) VALUES
        (1,'Kuliner',2,$1,now(),NULL),(2,'Gaji',1,$1,now(),NULL),(3,'Arsip',2,$1,now(),now()),(4,'Tanpa arah',NULL,$1,now(),NULL)")
        .bind(account_id).execute(&pool).await.unwrap();
    // 17-hour steps cover ten months and every hour; some rows are unusable.
    sqlx::query("INSERT INTO transaksikeuangan(id,name,id_akuntransaksi,category_id,jenis,nominal,transaksi_date,archived_at)
        SELECT n,'t',$1,NULLIF(n%5,0),CASE WHEN n%29=0 THEN 3 ELSE 1+n%2 END,CASE WHEN n%31=0 THEN NULL WHEN n%37=0 THEN -5 ELSE n%90+0.25 END,
        CASE WHEN n%41=0 THEN NULL ELSE TIMESTAMP '2026-01-01 00:00:00'+n*INTERVAL '17 hours' END,CASE WHEN n%43=0 THEN now() END
        FROM generate_series(1,430) n").bind(account_id).execute(&pool).await.unwrap();
    // One row is already part of the stored balance, as after an import.
    sqlx::query("UPDATE transaksikeuangan SET internalreference='LUNAS' WHERE id=2").execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO csv_settlementinstruction_akunkeuangan(instructionreference) VALUES('LUNAS')").execute(&pool).await.unwrap();
    sqlx::query("UPDATE akunkeuangan SET saldo=5000 WHERE id=$1").bind(account_id).execute(&pool).await.unwrap();
    let all = repo.fetch_transaksi_by_akun(account_id, email).await.unwrap();

    struct Entry { day: Option<String>, amount: Decimal, direction: i64, category: Option<i64>, mismatch: bool }
    let decimal = |v: &Value| v.to_string().parse::<Decimal>().ok();
    let mut invalid = Vec::new();
    let entries: Vec<Entry> = all.iter().filter_map(|row| {
        let day = row["transactionDate"].as_str().map(|v| v[..10].to_string());
        let (jenis, amount) = (row["jenis"].as_i64(), decimal(&row["nominal"]).filter(|v| !v.is_sign_negative()));
        let (Some(jenis @ 1..=2), Some(amount)) = (jenis, amount) else { invalid.push(day); return None };
        let kind = row["category"]["category_type"].as_i64();
        Some(Entry { day, amount, direction: kind.unwrap_or(jenis), category: row["category"]["id"].as_i64(), mismatch: kind.is_some_and(|k| k != jenis) })
    }).collect();
    assert!(invalid.len() > 10 && entries.iter().any(|e| e.mismatch) && entries.iter().any(|e| e.day.is_none()));

    for (from, to, jenis, category, interval) in [
        (Some("2026-08-01"), Some("2026-08-31"), None, None, "day"),
        (Some("2026-08-05"), Some("2026-08-05"), Some(2), None, "day"),
        (Some("2026-07-01"), Some("2026-09-30"), None, None, "month"),
        (Some("2026-06-01"), Some("2026-06-30"), Some(1), Some(2), "day"),
        (Some("2010-01-01"), Some("2026-12-31"), None, None, "year"),
        (Some("2026-05-10"), None, None, Some(1), "month"),
        (None, None, None, None, "month"),
    ] {
        let mut uri = format!("/api/v1/transaksikeuangan/report?idAkun={account_id}");
        for (name, value) in [("date_from", from.map(String::from)), ("date_to", to.map(String::from)),
            ("jenis", jenis.map(|v: i64| v.to_string())), ("category_id", category.map(|v: i64| v.to_string()))] {
            if let Some(value) = value { uri += &format!("&{name}={value}"); }
        }
        let fetch = |user: &'static str| {
            let (app, uri, repo) = (app.clone(), uri.clone(), repo.clone());
            async move {
                let response = app.oneshot(Request::builder().uri(uri).header(header::AUTHORIZATION, format!("Bearer {}", signed(&repo, user).await))
                    .body(Body::empty()).unwrap()).await.unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                serde_json::from_slice::<Value>(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
            }
        };
        let body = fetch(email).await;
        assert_eq!(body["IdAkun"], account_id);
        let report = &body["data"];
        let in_range = |day: &Option<String>| (from.is_none() && to.is_none())
            || day.as_deref().is_some_and(|d| from.is_none_or(|f| d >= f) && to.is_none_or(|t| d <= t));
        let selected = |e: &&Entry| jenis.is_none_or(|v| v == e.direction) && category.is_none_or(|v| e.category == Some(v));
        let chosen: Vec<&Entry> = entries.iter().filter(selected).filter(|e| in_range(&e.day)).collect();
        let total = |direction: i64| chosen.iter().filter(|e| e.direction == direction).map(|e| e.amount).sum::<Decimal>();
        assert!(!chosen.is_empty(), "{uri}");
        assert_eq!(report["count"], chosen.len(), "{uri}");
        assert_eq!(decimal(&report["income"]).unwrap(), total(1), "{uri}");
        assert_eq!(decimal(&report["expense"]).unwrap(), total(2), "{uri}");
        assert_eq!(decimal(&report["net"]).unwrap(), total(1) - total(2), "{uri}");
        assert_eq!(report["mismatched"], chosen.iter().filter(|e| e.mismatch).count(), "{uri}");
        assert_eq!(report["undated"], chosen.iter().filter(|e| e.day.is_none()).count(), "{uri}");
        if category.is_none() { assert_eq!(report["invalid"], invalid.iter().filter(|day| in_range(day)).count(), "{uri}"); }

        // Three whole months before the month of date_from.
        let averages = |start: &str, end: &str| {
            let mut sums = BTreeMap::<(Option<i64>, i64), Decimal>::new();
            for e in entries.iter().filter(selected).filter(|e| e.day.as_deref().is_some_and(|d| d >= start && d < end)) {
                *sums.entry((e.category, e.direction)).or_default() += e.amount;
            }
            sums
        };
        let previous = match from {
            Some("2026-08-01" | "2026-08-05") => Some(averages("2026-05-01", "2026-08-01")),
            Some("2026-07-01") => Some(averages("2026-04-01", "2026-07-01")),
            Some("2026-06-01") => Some(averages("2026-03-01", "2026-06-01")),
            Some("2026-05-10") => Some(averages("2026-02-01", "2026-05-01")),
            Some(_) => Some(BTreeMap::new()),
            None => None, // Relative to the current month.
        };
        let third = |sum: Decimal| (sum / Decimal::from(3)).round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero);
        let mut groups = BTreeMap::<(Option<i64>, i64), (Decimal, i64)>::new();
        for e in &chosen {
            let group = groups.entry((e.category, e.direction)).or_default();
            *group = (group.0 + e.amount, group.1 + 1);
        }
        let categories = report["categories"].as_array().unwrap();
        assert_eq!(categories.len(), groups.len(), "{uri}");
        for row in categories {
            let key = (row["category_id"].as_i64(), row["category_type"].as_i64().unwrap());
            assert_eq!((decimal(&row["amount"]).unwrap(), row["count"].as_i64().unwrap()), groups[&key], "{uri}");
            assert_eq!(row["category_name"].is_null(), key.0.is_none());
            if let Some(previous) = &previous {
                assert_eq!(decimal(&row["previous_three_month_average"]).unwrap(), third(previous.get(&key).copied().unwrap_or_default()), "{uri}");
            }
        }
        assert!(categories.windows(2).all(|w| decimal(&w[0]["amount"]) >= decimal(&w[1]["amount"])));
        if let Some(previous) = &previous {
            for (side, direction) in [("income", 1), ("expense", 2)] {
                let sum = previous.iter().filter(|((_, d), _)| *d == direction).map(|(_, v)| *v).sum();
                assert_eq!(decimal(&report["previous_three_month_average"][side]).unwrap(), third(sum), "{uri}");
            }
        }

        assert_eq!(report["interval"], interval, "{uri}");
        let width = match interval { "day" => 10, "month" => 7, _ => 4 };
        let buckets = report["buckets"].as_array().unwrap();
        assert!(buckets.windows(2).all(|w| w[0]["date"].as_str() < w[1]["date"].as_str()));
        let mut counted = Decimal::ZERO;
        for bucket in buckets {
            let prefix = &bucket["date"].as_str().unwrap()[..width];
            for (side, direction) in [("income", 1), ("expense", 2)] {
                let sum: Decimal = chosen.iter().filter(|e| e.direction == direction && e.day.as_deref().is_some_and(|d| d.starts_with(prefix))).map(|e| e.amount).sum();
                assert_eq!(decimal(&bucket[side]).unwrap(), sum, "{uri} {prefix}");
                counted += sum;
            }
        }
        assert_eq!(counted, chosen.iter().filter(|e| e.day.is_some()).map(|e| e.amount).sum::<Decimal>(), "{uri}");
        if let (Some(from), Some(to)) = (from, to) {
            assert_eq!((report["date_from"].as_str(), report["date_to"].as_str()), (Some(from), Some(to)));
        }

        // Balances count by `jenis` like the account does, so they lead to today's saldo.
        if jenis.is_none() && category.is_none() {
            let saldo = decimal(&repo.fetch_akun_keuangan_by_email(email).await.unwrap()[0]["saldo"]).unwrap();
            let since = |keep: &dyn Fn(&str) -> bool| all.iter().filter(|row| row["transactionDate"].as_str().is_some_and(|v| keep(&v[..10])))
                .filter_map(|row| Some(decimal(&row["nominal"])? * match row["jenis"].as_i64()? { 1 => Decimal::ONE, 2 => -Decimal::ONE, _ => return None }))
                .sum::<Decimal>();
            let (start, end) = (report["date_from"].as_str().unwrap(), report["date_to"].as_str().unwrap());
            assert_eq!(decimal(&report["opening_balance"]).unwrap(), saldo - since(&|day| day >= start), "{uri}");
            assert_eq!(decimal(&report["closing_balance"]).unwrap(), saldo - since(&|day| day > end), "{uri}");
            for bucket in buckets {
                let prefix = &bucket["date"].as_str().unwrap()[..width];
                assert_eq!(decimal(&bucket["balance"]).unwrap(), saldo - since(&|day| day > end || &day[..width] > prefix), "{uri} {prefix}");
            }
        } else {
            assert_eq!((&report["opening_balance"], &report["closing_balance"]), (&Value::Null, &Value::Null), "{uri}");
            assert!(report["transfer_net"].is_null() && buckets.iter().all(|bucket| bucket["balance"].is_null()), "{uri}");
        }

        let foreign = fetch("stranger@example.test").await;
        assert_eq!(foreign["data"]["closing_balance"], Value::Null);
        assert_eq!((&foreign["data"]["count"], &foreign["data"]["categories"], &foreign["data"]["invalid"]), (&json!(0), &json!([]), &json!(0)));
    }

    // The home screen's answer agrees with the same rows: 2026-08-05 is a Wednesday.
    for (date, first, week, month) in [
        ("2026-08-05", "2026-05-01", "2026-08-03", "2026-08-01"),
        ("2026-11-01", "2026-08-01", "2026-10-26", "2026-11-01"),
    ] {
        let (user, stranger) = (signed(&repo, email).await, signed(&repo, "stranger@example.test").await);
        let fetch = |token: String| {
            let request = Request::builder().uri(format!("/api/v1/transaksikeuangan/overview?idAkun={account_id}&date_to={date}&jenis=1"))
                .header(header::AUTHORIZATION, format!("Bearer {token}")).body(Body::empty()).unwrap();
            let app = app.clone();
            async move {
                let response = app.oneshot(request).await.unwrap();
                assert_eq!(response.status(), StatusCode::OK);
                serde_json::from_slice::<Value>(&response.into_body().collect().await.unwrap().to_bytes()).unwrap()
            }
        };
        let body = fetch(user).await;
        let data = &body["data"];
        assert_eq!((&body["IdAkun"], &data["date"]), (&json!(account_id), &json!(date)));
        let total = |direction: i64, keep: &dyn Fn(&str) -> bool| entries.iter()
            .filter(|e| e.direction == direction && e.day.as_deref().is_some_and(keep)).map(|e| e.amount).sum::<Decimal>();
        let daily = data["daily"].as_array().unwrap();
        assert_eq!((daily[0]["date"].as_str(), daily.last().unwrap()["date"].as_str()), (Some(first), Some(date)));
        assert!(daily.windows(2).all(|w| w[0]["date"].as_str() < w[1]["date"].as_str()));
        for row in daily {
            let day = row["date"].as_str().unwrap();
            assert_eq!(decimal(&row["income"]).unwrap(), total(1, &|d| d == day), "{day}");
            assert_eq!(decimal(&row["expense"]).unwrap(), total(2, &|d| d == day), "{day}");
        }
        for (name, from) in [("week", week), ("month", month)] {
            let period = &data[name];
            assert_eq!((period["date_from"].as_str(), period["date_to"].as_str()), (Some(from), Some(date)));
            let categories = period["categories"].as_array().unwrap();
            assert!(categories.windows(2).all(|w| decimal(&w[0]["amount"]) >= decimal(&w[1]["amount"])));
            for direction in [1, 2] {
                let sum: Decimal = categories.iter().filter(|c| c["category_type"] == direction).map(|c| decimal(&c["amount"]).unwrap()).sum();
                assert_eq!(sum, total(direction, &|d| d >= from && d <= date), "{name} {direction}");
            }
        }
        let foreign = fetch(stranger).await;
        assert_eq!(foreign["data"]["month"]["categories"], json!([]));
        assert!(foreign["data"]["daily"].as_array().unwrap().iter().all(|row| row["income"] == 0 && row["expense"] == 0));
    }
    pool.close().await;
    db.finish().await;
}

async fn signed(repo:&PostgresRepo,email: &str) -> String {
    auth::session_token(
        email,
        "http://localhost",
        "http://localhost/api/v1/user/loginv2",
        &auth::SecurityKey::Test,
        jiff::Timestamp::now().as_second(),
        &repo.session_version(email).await.unwrap().unwrap(),
    )
    .unwrap()
}

/// Give one user this level on one function through a role and profile of its own.
async fn grant(pool: &PgPool, email: &str, function: &str, level: i64) {
    let role: i64 = sqlx::query_scalar("INSERT INTO userrole(shortname,name,activation_status,last_update) VALUES($1,$1,'Active',LOCALTIMESTAMP) RETURNING id")
        .bind(format!("{function}_{level}")).fetch_one(pool).await.unwrap();
    sqlx::query("INSERT INTO userrolefunction(role_id,function_id,accesslevel_id) SELECT $1,id,$3 FROM security_function WHERE function_name=$2")
        .bind(role).bind(function).bind(level).execute(pool).await.unwrap();
    let profile: i64 = sqlx::query_scalar("INSERT INTO permissionprofile(name) VALUES('test') RETURNING id").fetch_one(pool).await.unwrap();
    sqlx::query("INSERT INTO permissionprofile_userrole VALUES($1,$2)").bind(profile).bind(role).execute(pool).await.unwrap();
    sqlx::query("INSERT INTO useraccountpermissionprofile SELECT id,$2 FROM users WHERE email=$1 AND ident_master IS NULL")
        .bind(email).bind(profile).execute(pool).await.unwrap();
}

/// Function names and levels held by the administrator role.
async fn admin_functions(pool: &PgPool) -> Vec<(String, i64)> {
    sqlx::query_as("SELECT f.function_name,rf.accesslevel_id FROM userrolefunction rf JOIN security_function f ON f.id=rf.function_id
        JOIN userrole r ON r.id=rf.role_id WHERE r.shortname='AKN_SECURITY_ADMIN' ORDER BY 1").fetch_all(pool).await.unwrap()
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn the_first_administrator_can_use_and_grant_every_menu() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    let pool = db.pool().await;
    repo.bootstrap_user("admin@example.test", "initial-password").await.unwrap();
    let held = admin_functions(&pool).await;
    assert_eq!(held.len(), 14);
    assert!(held.iter().all(|(_, level)| *level == 4));
    for name in ["AkunKeuangan", "Category", "Transaction", "AI Chatbot", "DailySchedule", "UserRoleManagement", "UserAccount"] {
        assert!(held.iter().any(|(held, _)| held == name), "{name}");
    }
    // Clients compare names without case; so does the server.
    repo.require_function("admin@example.test", "transaction", 4).await.unwrap();
    // Rights that were reduced later are not restored by another start-up grant.
    sqlx::query("DELETE FROM userrolefunction rf USING security_function f WHERE f.id=rf.function_id AND f.function_name='Transaction'").execute(&pool).await.unwrap();
    repo.grant_security_admin("admin@example.test").await.unwrap();
    assert_eq!(admin_functions(&pool).await.len(), 13);
    pool.close().await;
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn registering_menus_on_an_existing_database_keeps_its_grants() {
    let db = TestDb::new().await;
    let pool = db.pool().await;
    let mut old = sqlx::migrate!("./migrations/postgres");
    old.migrations = std::borrow::Cow::Owned(old.iter().take(5).cloned().collect());
    old.run(&pool).await.unwrap();
    sqlx::raw_sql("INSERT INTO security_function(function_name) VALUES('transaction');
        INSERT INTO userrole(shortname,name,activation_status,last_update,internal) VALUES
            ('AKN_SECURITY_ADMIN','Security administrator','Active',LOCALTIMESTAMP,true),('FINANCE','Finance','Active',LOCALTIMESTAMP,false);
        INSERT INTO userrolefunction(role_id,function_id,accesslevel_id)
            SELECT r.id,f.id,CASE f.function_name WHEN 'transaction' THEN 2 ELSE 4 END FROM userrole r, security_function f WHERE r.internal OR f.function_name='transaction';")
        .execute(&pool).await.unwrap();
    let repo = db.repo().await;
    let held = admin_functions(&pool).await;
    // One entry per menu: the imported name is reused, with the level it already had.
    assert_eq!(held.len(), 14);
    assert_eq!(held.iter().filter(|(name, _)| name.eq_ignore_ascii_case("transaction")).collect::<Vec<_>>(), [&("transaction".to_string(), 2)]);
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM userrolefunction rf JOIN userrole r ON r.id=rf.role_id WHERE r.shortname='FINANCE'")
        .fetch_one(&pool).await.unwrap(), 1);
    pool.close().await;
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn user_models_keep_their_last_editor_when_revisions_are_skipped() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    for email in ["admin@example.test", "member@example.test"] {
        repo.bootstrap_user(email, "initial-password").await.unwrap();
    }
    let admin = repo.resolve_actor_ident("admin@example.test").await.unwrap().unwrap();
    let member = repo.resolve_actor_ident("member@example.test").await.unwrap().unwrap();
    let request: UsersRequest = serde_json::from_value(json!({"name":"Member","email":"member@example.test","username":"member",
        "lifecycleEntity":{"identEntity":member,"activationType":{"identActivationType":1}}})).unwrap();
    repo.update_user_model(UsersRequest { actor_ident: Some(admin), ..request }).await.unwrap();
    for _ in 0..3 { repo.change_password(member, "replacement-password").await.unwrap(); }
    let models = repo.fetch_all_user_models().await.unwrap();
    assert_eq!(models.len(), 2);
    let model = models.iter().find(|m| m["ident"] == member).unwrap();
    assert!(model.to_string().contains("admin@example.test"), "{model}");
    // The current revision is not a master row and must still be assembled.
    let revision = repo.fetch_user_by_id(member).await.unwrap().unwrap()["identRevision"].as_i64().unwrap();
    let raw = repo.fetch_user_by_id(revision).await.unwrap().unwrap();
    assert_eq!(repo.user_model(raw).await.unwrap()["ident"], revision);
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn current_user_roles_profiles_and_frontend_forms_work_without_frontend_changes() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    repo.bootstrap_user("admin@example.test", "password")
        .await
        .unwrap();
    let app = router(Arc::new(AppState {
        repo: repo.clone(),
        security_key: auth::SecurityKey::Test,
    }));
    let admin = signed(&repo,"admin@example.test").await;
    let form = "application/x-www-form-urlencoded";
    let jm = "application/json";
    let base = "/api/v2/user";
    for endpoint in [
        "fetchUserRoles",
        "fetchPoAUserRoles",
        "getAllPermissionFunctions",
        "getAuthLevels",
        "getAccessLevels",
        "fetchAuthorizedPermissionProfiles",
        "getUserRoles/*",
    ] {
        let (status, body) = send(
            &app,
            "GET",
            &format!("{base}/{endpoint}"),
            Some(&admin),
            "",
            form,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{endpoint}: {body}");
        assert!(body.is_array());
        assert_eq!(
            send(&app, "GET", &format!("{base}/{endpoint}"), None, "", form)
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    let (_, catalog) = send(
        &app,
        "GET",
        &format!("{base}/getAllPermissionFunctions"),
        Some(&admin),
        "",
        form,
    )
    .await;
    let function = catalog[0]["function"]["identFunction"].as_i64().unwrap();
    let role_form=format!("shortname=FIN_VIEW&name=Finance+view&activationStatus=Active&applicableForPOA=true&userRoleFunctions[0].function.identFunction={function}&userRoleFunctions[0].accessLevel.identAccessLevel=2");
    let (status, role) = send(
        &app,
        "POST",
        &format!("{base}/create-user-role"),
        Some(&admin),
        &role_form,
        form,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{role}");
    let role_id = role["identUserRole"].as_i64().unwrap();
    assert_eq!(role["name"], "Finance view");
    assert_eq!(role["applicableForPOA"], true);
    assert_eq!(role["userRoleFunctions"][0]["ident"], 0);
    assert_eq!(role["userRoleFunctions"][0]["accessLevel"]["view"], true);
    assert_eq!(
        send(
            &app,
            "POST",
            &format!("{base}/create-user-role"),
            Some(&admin),
            &role_form.replace("FIN_VIEW", "fin_view"),
            form
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    for bad in [
        "shortname=x&activationStatus=invalid",
        "shortname=x&userRoleFunctions[256].function.identFunction=1",
        "shortname=x&userRoleFunctions[0].accessLevel.identAccessLevel=oops",
    ] {
        assert_eq!(
            send(
                &app,
                "POST",
                &format!("{base}/create-user-role"),
                Some(&admin),
                bad,
                form
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (status, profile) = send(
        &app,
        "POST",
        &format!("{base}/create-permission-profile"),
        Some(&admin),
        &format!("name=Finance+profile&userRoles[0].xmlIdentifier={role_id}"),
        form,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{profile}");
    let profile_id = profile["identPermissionProfile"].as_i64().unwrap();
    let body = json!({"name":"Viewer","email":"viewer@example.test","username":"viewer","password":"initial-password",
        "permissionProfiles":[{"xmlIdentifier":profile_id.to_string()}],"lifecycleEntity":{"activationType":{"identActivationType":1}}});
    let (status, user) = send(&app, "POST", base, Some(&admin), &body.to_string(), jm).await;
    assert_eq!(status, StatusCode::OK, "{user}");
    let user_id = user["ident"].as_i64().unwrap();
    assert_eq!(user["lifecycleEntity"]["identEntity"], user_id);
    assert_eq!(
        user["permissionProfiles"][0]["userRoles"][0]["identUserRole"],
        role_id
    );
    assert_eq!(
        user["lifecycleEntity"]["lastUpdateUser"]["email"],
        "admin@example.test"
    );
    let viewer = signed(&repo,"viewer@example.test").await;
    let (status, users) = send(&app, "GET", base, Some(&viewer), "", jm).await;
    assert_eq!(status, StatusCode::OK, "{users}");
    assert!(users
        .as_array()
        .unwrap()
        .iter()
        .any(|u| u["ident"] == user_id));
    // Batched list hydration must retain the complete nested DTO, including
    // actor lifecycle, ordered functions/access levels and profile roles.
    let individual = repo.user_model(repo.fetch_user_by_id(user_id).await.unwrap().unwrap())
        .await.unwrap();
    assert_eq!(users.as_array().unwrap().iter().find(|u|u["ident"]==user_id).unwrap(), &individual);
    let (status, denied) = send(&app, "POST", base, Some(&viewer), &body.to_string(), jm).await;
    assert_eq!(status, StatusCode::NOT_ACCEPTABLE);
    assert_eq!(
        denied,
        json!({"response":"User have insufficient accesslevel for function 'UserAccount'."})
    );
    let before = repo.fetch_user_by_id(user_id).await.unwrap().unwrap();
    let update = json!({"name":"Renamed viewer","email":"viewer@example.test","username":"viewer",
        "permissionProfiles":[{"identPermissionProfile":profile_id}],
        "lifecycleEntity":{"identEntity":user_id,"identRevision":99999999,"activationType":{"identActivationType":1}}});
    let (status, changed) = send(&app, "PUT", base, Some(&admin), &update.to_string(), jm).await;
    assert_eq!(status, StatusCode::OK, "{changed}");
    assert_eq!(changed["ident"], user_id);
    assert_eq!(changed["name"], "Renamed viewer");
    assert_ne!(
        changed["lifecycleEntity"]["identRevision"],
        before["identRevision"]
    );
    assert_ne!(changed["lifecycleEntity"]["identRevision"], 99999999);
    let after = repo.fetch_user_by_id(user_id).await.unwrap().unwrap();
    for key in ["password", "pwdHash", "salt", "createdDate"] {
        assert_eq!(after[key], before[key], "{key}");
    }
    assert!(after["updatedDate"].is_string());
    for login in [false, true] {
        let ok = if login {
            repo.authenticate_user_v2("viewer@example.test", "initial-password")
                .await
                .unwrap()
        } else {
            repo.authenticate_user_by_email("viewer@example.test", "initial-password")
                .await
                .unwrap()
        };
        assert!(ok);
    }
    let current_revision = after["identRevision"].as_i64().unwrap();
    let revision = repo
        .user_model(
            repo.fetch_user_by_id(current_revision)
                .await
                .unwrap()
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        revision["permissionProfiles"][0]["identPermissionProfile"],
        profile_id
    );
    let mut bad = update.clone();
    bad["name"] = json!("Must rollback");
    bad["permissionProfiles"] = json!([{"identPermissionProfile":9223372036854770000_i64}]);
    assert_eq!(
        send(&app, "PUT", base, Some(&admin), &bad.to_string(), jm)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        repo.fetch_user_by_id(user_id).await.unwrap().unwrap(),
        after
    );
    let role_update=format!("identUserRole={role_id}&{role_form}&description=Updated&userRoleFunctions[0].accessLevel.identAccessLevel=4");
    let (status, role_changed) = send(
        &app,
        "PUT",
        &format!("{base}/update-user-role"),
        Some(&admin),
        &role_update,
        form,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{role_changed}");
    assert_eq!(
        role_changed["userRoleFunctions"][0]["accessLevel"]["approve"],
        true
    );
    repo.require_function("viewer@example.test", "UserAccount", 4)
        .await
        .unwrap();
    let profile_update=format!("identPermissionProfile={profile_id}&name=Updated+profile&userRoles[0].identUserRole={role_id}");
    let (status, changed_profile) = send(
        &app,
        "PUT",
        &format!("{base}/update-permission-profile"),
        Some(&admin),
        &profile_update,
        form,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{changed_profile}");
    assert_eq!(changed_profile["name"], "Updated profile");
    let password = json!({"identUser":user_id,"newPassword":"changed-password"});
    let (status, response) = send(
        &app,
        "POST",
        &format!("{base}/change-password"),
        Some(&admin),
        &password.to_string(),
        jm,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{response}");
    assert!(repo
        .authenticate_user_v2("viewer@example.test", "changed-password")
        .await
        .unwrap());
    assert!(repo
        .authenticate_user_by_email("viewer@example.test", "changed-password")
        .await
        .unwrap());
    assert!(!repo
        .authenticate_user_v2("viewer@example.test", "initial-password")
        .await
        .unwrap());
    let (_, fetched) = send(
        &app,
        "GET",
        &format!("{base}/{user_id}"),
        Some(&admin),
        "",
        jm,
    )
    .await;
    assert_eq!(
        fetched["permissionProfiles"][0]["identPermissionProfile"],
        profile_id
    );
    let (status, deactivated) = send(
        &app,
        "POST",
        &format!("{base}/deactivate-permission-profile"),
        Some(&admin),
        &profile_update,
        form,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{deactivated}");
    assert_eq!(
        deactivated["deactivationDate"],
        akunkeuangan_service::util::app_now().date().to_string()
    );
    assert_eq!(send(&app,"GET",base,Some(&viewer),"",jm).await.0, StatusCode::UNAUTHORIZED);
    let viewer = signed(&repo,"viewer@example.test").await;
    assert_eq!(send(&app,"GET",base,Some(&viewer),"",jm).await.0, StatusCode::NOT_ACCEPTABLE);
    let (_, disposable) = send(&app,"POST",&format!("{base}/create-user-role"),Some(&admin),
        "shortname=TEMPORARY&name=Temporary&activationStatus=Active",form).await;
    let legacy = format!("{base}/update-user-role?identUserRole={}",disposable["identUserRole"]);
    assert_eq!(send(&app,"DELETE",&legacy,Some(&admin),"",form).await,(StatusCode::OK,Value::Null));
    assert_eq!(send(&app,"DELETE",&legacy,Some(&admin),"",form).await.0,StatusCode::NOT_FOUND);
    // Referenced role deletion rolls back; an independent role can be removed.
    assert_eq!(
        send(
            &app,
            "DELETE",
            &format!("{base}/delete-user-role"),
            Some(&admin),
            &format!("identUserRole={role_id}"),
            form
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let (_, unused) = send(
        &app,
        "POST",
        &format!("{base}/create-user-role"),
        Some(&admin),
        "shortname=UNUSED&name=Unused&activationStatus=Active",
        form,
    )
    .await;
    assert_eq!(
        send(
            &app,
            "DELETE",
            &format!("{base}/delete-user-role"),
            Some(&admin),
            &format!("identUserRole={}", unused["identUserRole"]),
            form
        )
        .await,
        (StatusCode::OK, Value::Null)
    );
    let (_, roles) = send(
        &app,
        "GET",
        &format!("{base}/fetchUserRoles"),
        Some(&admin),
        "",
        form,
    )
    .await;
    let internal = roles
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["internal"] == true)
        .unwrap();
    assert_eq!(
        send(
            &app,
            "PUT",
            &format!("{base}/update-user-role"),
            Some(&admin),
            &format!(
                "identUserRole={}&shortname=HACK&internal=false",
                internal["identUserRole"]
            ),
            form
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(
            &app,
            "DELETE",
            &format!("{base}/delete-user-role"),
            Some(&admin),
            &format!("identUserRole={}", internal["identUserRole"]),
            form
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    drop(app);
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn own_profiles_match_the_full_user_model() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    repo.bootstrap_user("admin@example.test", "initial-password").await.unwrap();
    repo.provision_security_admin("admin@example.test").await.unwrap();
    let models = repo.fetch_all_user_models().await.unwrap();
    let mut profiles = models[0]["permissionProfiles"].as_array().unwrap().clone();
    let roles = profiles[0]["userRoles"].clone();
    // One shared and one individual profile: the latter also refers to its owner.
    profiles.push(json!({"name":"own","userRoles":roles}));
    let request: UsersRequest = serde_json::from_value(json!({"name":"Member","email":"member@example.test","username":"member",
        "password":"initial-password","permissionProfiles":profiles,"lifecycleEntity":{"activationType":{"identActivationType":1}}})).unwrap();
    repo.create_user_model(request).await.unwrap();
    let models = repo.fetch_all_user_models().await.unwrap();
    assert_eq!(models.len(), 2);
    for model in &models {
        let own = repo.security_query(security::SecurityQuery::AuthorizedProfiles, model["email"].as_str().unwrap()).await.unwrap();
        assert!(!own.as_array().unwrap().is_empty());
        assert_eq!(own, model["permissionProfiles"]);
    }
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn idle_connections_that_were_cut_are_replaced() {
    let db = TestDb::new().await;
    // The service connects through a relay, so the test can cut its connections.
    let target = (db.options.get_host().to_string(), db.options.get_port());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let relays = Arc::new(tokio::sync::Mutex::new(tokio::task::JoinSet::new()));
    let open = relays.clone();
    let relay = tokio::spawn(async move {
        while let Ok((mut client, _)) = listener.accept().await {
            let target = target.clone();
            open.lock().await.spawn(async move {
                let mut server = tokio::net::TcpStream::connect(target).await.unwrap();
                let _ = tokio::io::copy_bidirectional(&mut client, &mut server).await;
            });
        }
    });
    let options = db.options.clone().host("127.0.0.1").port(port);
    let repo = PostgresRepo::connect_with_options(options, true).await.unwrap();
    repo.bootstrap_user("admin@example.test", "initial-password").await.unwrap();
    relays.lock().await.shutdown().await;
    // Longer than the idle time after which connections are checked before use.
    tokio::time::sleep(std::time::Duration::from_secs(6)).await;
    for _ in 0..5 {
        assert!(repo.session_version("admin@example.test").await.unwrap().is_some());
    }
    drop(repo);
    relay.abort();
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn the_last_administrator_cannot_be_locked_out() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    repo.bootstrap_user("admin@example.test", "initial-password").await.unwrap();
    let id = repo.resolve_actor_ident("admin@example.test").await.unwrap().unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let token = signed(&repo, "admin@example.test").await;
    let model = send(&app, "GET", &format!("/api/v2/user/{id}"), Some(&token), "", "application/json").await.1;
    let profile = model["permissionProfiles"][0]["identPermissionProfile"].as_i64().unwrap();
    let user = |activation: i64, profiles: Value| json!({"name":"Admin","email":"admin@example.test","username":"admin@example.test",
        "permissionProfiles":profiles,"lifecycleEntity":{"identEntity":id,"activationType":{"identActivationType":activation}}}).to_string();
    let own = json!([{"identPermissionProfile":profile}]);
    let form = "application/x-www-form-urlencoded";
    let deactivate = format!("identPermissionProfile={profile}");
    for (method, path, body, media) in [
        ("PUT", "/api/v2/user", user(5, own.clone()), "application/json"),
        ("PUT", "/api/v2/user", user(1, json!([])), "application/json"),
        ("POST", "/api/v2/user/deactivate-permission-profile", deactivate.clone(), form),
    ] {
        assert_eq!(send(&app, method, path, Some(&token), &body, media).await.0, StatusCode::CONFLICT, "{body}");
        repo.require_function("admin@example.test", "UserAccount", 4).await.unwrap();
    }
    // Rights that end on a later date would lock everyone out on that date.
    let role = &model["permissionProfiles"][0]["userRoles"][0]["identUserRole"];
    let schedule = format!("identPermissionProfile={profile}&name=Admin&deactivationDate=2999-01-01&userRoles[0].identUserRole={role}");
    let schedule = |token: String| {
        let (app, schedule) = (app.clone(), schedule.clone());
        async move { send(&app, "PUT", "/api/v2/user/update-permission-profile", Some(&token), &schedule, form).await }
    };
    assert_eq!(schedule(token.clone()).await.0, StatusCode::CONFLICT);
    // Ordinary edits still work, and a second administrator lifts the restriction.
    assert_eq!(send(&app, "PUT", "/api/v2/user", Some(&token), &user(1, own.clone()), "application/json").await.0, StatusCode::OK);
    repo.bootstrap_user("second@example.test", "initial-password").await.unwrap();
    let token = signed(&repo, "second@example.test").await;
    let (status, scheduled) = schedule(token.clone()).await;
    assert_eq!(status, StatusCode::OK, "{scheduled}");
    assert_eq!(send(&app, "PUT", "/api/v2/user", Some(&token), &user(5, own), "application/json").await.0, StatusCode::OK);
    drop(app);
    drop(repo);
    db.finish().await;
}

/// POSTGRES_BOOTSTRAP_ADMIN_EMAIL often stays set; rights that were taken away
/// must not return at the next start, unless nobody else could restore access.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn a_start_up_grant_happens_once_but_still_recovers_a_lost_administrator() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    let pool = db.pool().await;
    let email = "operator@example.test";
    repo.create_user_model(new_user(email)).await.unwrap();
    assert!(repo.provision_security_admin(email).await.unwrap());
    repo.require_function(email, "UserAccount", 4).await.unwrap();
    repo.bootstrap_user("second@example.test", "initial-password").await.unwrap();
    let id = repo.resolve_actor_ident(email).await.unwrap().unwrap();
    sqlx::query("DELETE FROM useraccountpermissionprofile WHERE user_id=$1").bind(id).execute(&pool).await.unwrap();
    assert!(!repo.provision_security_admin(email).await.unwrap());
    assert!(repo.require_function(email, "UserAccount", 4).await.is_err());
    // Also when the profiles themselves have expired.
    sqlx::query("UPDATE permissionprofile SET deactivation_date='2000-01-01'").execute(&pool).await.unwrap();
    assert!(repo.provision_security_admin(email).await.unwrap());
    repo.require_function(email, "UserAccount", 4).await.unwrap();
    pool.close().await;
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn duplicate_emails_do_not_stop_the_service_and_are_refused_once_resolved() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    let pool = db.pool().await;
    let insert = "INSERT INTO users(name,email,username,ident_activationtype,ident_revisionstate) VALUES('Twin','twin@example.test','twin',1,1) RETURNING id";
    let first: i64 = sqlx::query_scalar(insert).fetch_one(&pool).await.unwrap();
    assert!(sqlx::query_scalar::<_, i64>(insert).fetch_one(&pool).await.is_err());
    // Databases imported before the index existed can hold duplicates.
    sqlx::query("DROP INDEX users_master_email_key").execute(&pool).await.unwrap();
    sqlx::query_scalar::<_, i64>(insert).fetch_one(&pool).await.unwrap();
    let (lines, guard) = capture_logs();
    let second = db.repo().await;
    drop(guard);
    let text = String::from_utf8(lines.lock().unwrap().clone()).unwrap();
    assert!(text.contains("duplicates=1") && !text.contains("twin@example.test"), "{text}");
    sqlx::query("DELETE FROM users WHERE id=$1").bind(first).execute(&pool).await.unwrap();
    let third = db.repo().await;
    assert!(sqlx::query_scalar::<_, i64>(insert).fetch_one(&pool).await.is_err());
    pool.close().await;
    drop((repo, second, third));
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn logout_ends_every_session_of_that_user_only() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    for email in ["leaving@example.test", "staying@example.test"] {
        repo.bootstrap_user(email, "initial-password").await.unwrap();
    }
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let (phone, laptop) = (signed(&repo, "leaving@example.test").await, signed(&repo, "leaving@example.test").await);
    let other = signed(&repo, "staying@example.test").await;
    let (path, jm) = ("/api/v1/user/logout", "application/json");
    assert_eq!(send(&app, "POST", path, None, "", jm).await.0, StatusCode::FORBIDDEN);
    assert_eq!(send(&app, "POST", path, Some(&phone), "", jm).await, (StatusCode::OK, json!(true)));
    for (token, expected) in [(&phone, StatusCode::UNAUTHORIZED), (&laptop, StatusCode::UNAUTHORIZED), (&other, StatusCode::OK)] {
        assert_eq!(send(&app, "GET", "/api/v1/akunkeuangan", Some(token), "", jm).await.0, expected);
    }
    let again = signed(&repo, "leaving@example.test").await;
    assert_eq!(send(&app, "GET", "/api/v1/akunkeuangan", Some(&again), "", jm).await.0, StatusCode::OK);
    let (event, entries) = latest_audit(&app, &other, path).await;
    assert_eq!(event["userName"], "AKN/LEAVING@EXAMPLE.TEST");
    assert_eq!((audit_names(&entries), &entries[0]["data"]), (vec![("RESULT", "User")], &json!("Logout")));
    drop(app);
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn users_do_not_see_which_administrator_changed_their_record() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    repo.bootstrap_user("admin@example.test", "initial-password").await.unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let admin = signed(&repo, "admin@example.test").await;
    let jm = "application/json";
    let body = json!({"name":"Member","email":"member@example.test","username":"member","password":"initial-password",
        "lifecycleEntity":{"activationType":{"identActivationType":1}}}).to_string();
    let (status, created) = send(&app, "POST", "/api/v2/user", Some(&admin), &body, jm).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let path = format!("/api/v2/user/{}", created["ident"]);
    let member = signed(&repo, "member@example.test").await;
    let (_, seen) = send(&app, "GET", &path, Some(&member), "", jm).await;
    assert_eq!(seen["email"], "member@example.test");
    assert!(seen["lifecycleEntity"]["lastUpdateUser"].is_null(), "{seen}");
    let (_, seen) = send(&app, "GET", &path, Some(&admin), "", jm).await;
    assert_eq!(seen["lifecycleEntity"]["lastUpdateUser"]["email"], "admin@example.test");
    drop(app);
    drop(repo);
    db.finish().await;
}

/// The service must work with a role that cannot change the schema, read the
/// migration history or rewrite the audit trail.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn the_service_runs_with_a_restricted_database_role() {
    let db = TestDb::new().await;
    let owner = db.repo().await;
    let role = format!("app_{}", uuid::Uuid::new_v4().simple());
    // Neither the owner itself nor an existing administrative role is taken over.
    let current: String = sqlx::query_scalar("SELECT current_user::text").fetch_one(&db.admin).await.unwrap();
    sqlx::query(&format!("CREATE ROLE {role} CREATEROLE")).execute(&db.admin).await.unwrap();
    for refused in [&current, &role] {
        assert!(owner.provision_runtime_role(refused, "isolated-password").await.is_err(), "{refused}");
    }
    sqlx::query(&format!("DROP ROLE {role}")).execute(&db.admin).await.unwrap();
    // Repeatable, and values are quoted.
    for password in ["first", "it's \\ \"quoted\" %L"] {
        owner.provision_runtime_role(&role, password).await.unwrap();
    }
    let options = db.options.clone().username(&role).password("it's \\ \"quoted\" %L");
    let repo = Arc::new(PostgresRepo::connect_with_options(options.clone(), false).await.unwrap());
    let email = "admin@example.test";
    repo.bootstrap_user(email, "initial-password").await.unwrap();
    assert!(repo.login_session(email, "initial-password", true).await.unwrap().is_some());
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let token = signed(&repo, email).await;
    let (accounts, categories, transactions, jm) = ("/api/v1/akunkeuangan", "/api/v1/category", "/api/v1/transaksikeuangan", "application/json");
    let post = |path: &'static str, body: Value| {
        let (app, token) = (app.clone(), token.clone());
        async move {
            let (status, value) = send(&app, "POST", path, Some(&token), &body.to_string(), jm).await;
            assert_eq!(status, StatusCode::OK, "{path}: {value}");
        }
    };
    post(accounts, json!({"name":"Dompet","description":"Tunai","accountType":1,"lifecycleEntity":{"identActivationType":1}})).await;
    let account = repo.fetch_akun_keuangan_by_email(email).await.unwrap()[0]["id"].as_i64().unwrap();
    post(categories, json!({"category_name":"Gaji","category_type":1,"akunKeuangan":{"id":account}})).await;
    let category = repo.fetch_categories(account, email).await.unwrap()[0]["id"].as_i64().unwrap();
    post(transactions, json!({"name":"Gaji","description":"-","idAkunKeuangan":account,"jenis":1,"nominal":1000,
        "category":{"id":category},"transactionDate":"2026-12-01T01:00:00.000Z"})).await;
    let (_, list) = send(&app, "GET", &format!("{transactions}/lists?idAkun={account}"), Some(&token), "", jm).await;
    let id = list["data"][0]["id"].as_i64().unwrap_or_else(|| panic!("{list}"));
    for path in [format!("{transactions}/{id}"), format!("{categories}/{category}"), format!("{accounts}/{account}")] {
        let (status, value) = send(&app, "DELETE", &path, Some(&token), "", jm).await;
        assert_eq!(status, StatusCode::OK, "{path}: {value}");
    }
    assert_eq!(send(&app, "GET", "/event/events", Some(&token), "", jm).await.0, StatusCode::OK);
    let pool = PgPool::connect_with(options).await.unwrap();
    for statement in ["CREATE TABLE extra(id int)", "DROP TABLE users", "SELECT 1 FROM _sqlx_migrations",
        "DELETE FROM auditevent", "UPDATE auditevententry SET entrydata='x'", "CREATE ROLE another"] {
        let error = sqlx::query(statement).execute(&pool).await.unwrap_err();
        assert_eq!(error.as_database_error().unwrap().code().as_deref(), Some("42501"), "{statement}: {error}");
    }
    pool.close().await;
    drop(app);
    drop(repo);
    sqlx::query(&format!("DROP OWNED BY {role}")).execute(&db.admin).await.unwrap();
    sqlx::query(&format!("DROP ROLE {role}")).execute(&db.admin).await.unwrap();
    drop(owner);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn individual_permission_profiles_are_owned_cloned_and_rolled_back_atomically() {
    let db = TestDb::new().await;
    let repo = db.repo().await;
    repo.bootstrap_user("admin@example.test", "password")
        .await
        .unwrap();
    let mut req:UsersRequest=serde_json::from_value(json!({"name":"Individual","email":"individual@example.test","username":"individual","password":"secret",
        "permissionProfiles":[{"name":"ignored","userRoles":[]}],"lifecycleEntity":{"activationType":{"identActivationType":1}}})).unwrap();
    let created = repo.create_user_model(req.clone()).await.unwrap();
    let id = created["ident"].as_i64().unwrap();
    let profile = &created["permissionProfiles"][0];
    assert_eq!(profile["name"], "AKN/INDIVIDUAL");
    assert_eq!(profile["individual"], true);
    assert_eq!(profile["userAccount"]["ident"], id);
    req.password = None;
    req.lifecycle_entity =
        Some(json!({"identEntity":id,"activationType":{"identActivationType":1}}));
    req.permission_profiles =
        Some(serde_json::from_value(created["permissionProfiles"].clone()).unwrap());
    req.username = Some("renamed-login".into());
    let requested_profile = &mut req.permission_profiles.as_mut().unwrap()[0];
    requested_profile.name = Some("AKN/FINANCE_CUSTOM".into());
    requested_profile.deactivation_date =
        Some(jiff::civil::Date::new(2030, 1, 2).unwrap());
    let updated = repo.update_user_model(req.clone()).await.unwrap();
    assert_ne!(
        updated["permissionProfiles"][0]["identPermissionProfile"],
        profile["identPermissionProfile"]
    );
    assert_eq!(updated["permissionProfiles"][0]["userAccount"]["ident"], id);
    assert_eq!(
        updated["permissionProfiles"][0]["name"],
        "AKN/FINANCE_CUSTOM"
    );
    assert_eq!(
        updated["permissionProfiles"][0]["deactivationDate"],
        "2030-01-02"
    );
    // Java only derives AKN/USERNAME for a new individual profile. An existing
    // profile's name/roles/date survive cloning even when username is absent.
    let mut without_username = req.clone();
    without_username.username = None;
    without_username.permission_profiles =
        Some(serde_json::from_value(updated["permissionProfiles"].clone()).unwrap());
    let updated = repo.update_user_model(without_username).await.unwrap();
    assert_eq!(updated["permissionProfiles"].as_array().unwrap().len(), 1);
    assert_eq!(
        updated["permissionProfiles"][0]["name"],
        "AKN/FINANCE_CUSTOM"
    );
    assert_eq!(
        updated["permissionProfiles"][0]["deactivationDate"],
        "2030-01-02"
    );
    assert!(repo
        .authenticate_user_v2("individual@example.test", "secret")
        .await
        .unwrap());
    let pool = db.pool().await;
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM permissionprofile")
        .fetch_one(&pool)
        .await
        .unwrap();
    req.permission_profiles = Some(
        serde_json::from_value(json!([{"userRoles":[{"identUserRole":9223372036854770000_i64}]}]))
            .unwrap(),
    );
    assert!(repo.update_user_model(req).await.is_err());
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM permissionprofile")
            .fetch_one(&pool)
            .await
            .unwrap(),
        count
    );
    let existing = repo
        .user_model(repo.fetch_user_by_id(id).await.unwrap().unwrap())
        .await
        .unwrap();
    assert_eq!(
        existing["permissionProfiles"],
        updated["permissionProfiles"]
    );
    assert!(repo
        .require_function("individual@example.test", "UserAccount", 2)
        .await
        .is_err());
    repo.grant_security_admin("individual@example.test")
        .await
        .unwrap();
    repo.grant_security_admin("individual@example.test")
        .await
        .unwrap();
    repo.require_function("individual@example.test", "UserAccount", 4)
        .await
        .unwrap();
    pool.close().await;
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn login_does_the_same_work_for_unknown_inactive_and_legacy_accounts() {
    let db = TestDb::new().await;
    let pool = db.pool().await;
    let repo = db.repo().await;
    repo.bootstrap_user("active@example.test", "initial-password").await.unwrap();
    let salt = auth::new_password_salt();
    sqlx::query("INSERT INTO users(id,email,pwd,salt,ident_activationtype,ident_revisionstate) VALUES
        (900001,'legacy@example.test',$1,$2,1,1),(900002,'inactive@example.test',$1,$2,5,1)")
        .bind(auth::hash_password_sha256(&salt, "initial-password")).bind(&salt).execute(&pool).await.unwrap();
    let mut fastest = Vec::new();
    for email in ["active@example.test", "missing@example.test", "inactive@example.test", "legacy@example.test"] {
        let mut best = std::time::Duration::MAX;
        for _ in 0..5 {
            let start = std::time::Instant::now();
            assert!(repo.login_session(email, "wrong-password", true).await.unwrap().is_none());
            best = best.min(start.elapsed());
        }
        fastest.push(best);
    }
    // Without a dummy verification the difference is about a hundredfold.
    assert!(fastest.iter().all(|t| *t * 3 > fastest[0]), "{fastest:?}");
    pool.close().await;
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn security_upgrade_migrates_imported_credentials_and_requires_explicit_admin_grant() {
    let db = TestDb::new().await;
    let pool = db.pool().await;
    let mut old = sqlx::migrate!("./migrations/postgres");
    old.migrations = std::borrow::Cow::Owned(old.iter().take(1).cloned().collect());
    old.run(&pool).await.unwrap();
    let salt = auth::new_password_salt();
    let sha1 = auth::hash_password_sha1("imported-password");
    let sha256 = auth::hash_password_sha256(&salt, "imported-password");
    sqlx::query("INSERT INTO users(id,name,email,username,password,pwd,salt,ident_activationtype,ident_revisionstate) VALUES(42,'Imported','imported@example.test','imported',$1,$2,$3,1,1)")
        .bind(&sha1).bind(&sha256).bind(&salt).execute(&pool).await.unwrap();
    let repo = db.repo().await;
    let before=repo.session_version("imported@example.test").await.unwrap();
    assert!(!repo.authenticate_user_v2("imported@example.test","wrong").await.unwrap());
    assert_eq!(before,repo.session_version("imported@example.test").await.unwrap());
    assert!(repo
        .authenticate_user_by_email("imported@example.test", "imported-password")
        .await
        .unwrap());
    assert!(repo
        .authenticate_user_v2("imported@example.test", "imported-password")
        .await
        .unwrap());
    assert!(repo
        .require_function("imported@example.test", "UserAccount", 2)
        .await
        .is_err());
    assert!(repo
        .grant_security_admin("missing@example.test")
        .await
        .is_err());
    repo.grant_security_admin("imported@example.test")
        .await
        .unwrap();
    repo.grant_security_admin("imported@example.test")
        .await
        .unwrap();
    repo.require_function("imported@example.test", "UserAccount", 4)
        .await
        .unwrap();
    let (password, pwd, actual_salt): (Option<String>, String, Option<String>) =
        sqlx::query_as("SELECT password,pwd,salt FROM users WHERE id=42")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert!(password.is_none() && actual_salt.is_none());
    assert!(pwd.starts_with("$argon2id$"));
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM permissionprofile WHERE user_id=42")
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    let restarted = db.repo().await;
    restarted
        .require_function("imported@example.test", "UserAccount", 4)
        .await
        .unwrap();
    let model = restarted
        .user_model(restarted.fetch_user_by_id(42).await.unwrap().unwrap())
        .await
        .unwrap();
    assert_eq!(model["ident"], 42);
    assert_eq!(model["permissionProfiles"].as_array().unwrap().len(), 1);
    pool.close().await;
    drop(repo);
    drop(restarted);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn a_password_reset_records_the_administrator_who_did_it() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    for email in ["first@example.test", "second@example.test", "member@example.test"] {
        repo.bootstrap_user(email, "initial-password").await.unwrap();
    }
    let id = |email: &'static str| { let repo = repo.clone(); async move { repo.resolve_actor_ident(email).await.unwrap().unwrap() } };
    let (first, second, member) = (id("first@example.test").await, id("second@example.test").await, id("member@example.test").await);
    let request: UsersRequest = serde_json::from_value(json!({"name":"Member","email":"member@example.test","username":"member",
        "lifecycleEntity":{"identEntity":member,"activationType":{"identActivationType":1}}})).unwrap();
    repo.update_user(UsersRequest { actor_ident: Some(first), ..request }).await.unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let token = signed(&repo, "second@example.test").await;
    let body = json!({"identUser":member,"newPassword":"replacement-password"}).to_string();
    let (status, _) = send(&app, "POST", "/api/v2/user/change-password", Some(&token), &body, "application/json").await;
    assert_eq!(status, StatusCode::OK);
    let user = repo.fetch_user_by_id(member).await.unwrap().unwrap();
    assert_eq!(user["lastUpdateUserIdent"], second);
    let revision = repo.fetch_user_by_id(user["identRevision"].as_i64().unwrap()).await.unwrap().unwrap();
    assert_eq!(revision["lastUpdateUserIdent"], second);
    drop(app);
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn postgres_http_contract_auth_validation_and_frontend_payloads() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    repo.bootstrap_user("admin@example.test", "password")
        .await
        .unwrap();
    let app = router(Arc::new(AppState {
        repo: repo.clone(),
        security_key: auth::SecurityKey::Test,
    }));
    let form = "application/x-www-form-urlencoded";
    let json_media = "application/json";
    assert_eq!(
        send(
            &app,
            "GET",
            "/health/ready",
            Some("invalid"),
            "",
            json_media
        )
        .await,
        (StatusCode::OK, json!({"status":"UP"}))
    );
    assert_eq!(
        send(&app, "GET", "/api/v2/user", None, "", json_media)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(&app, "GET", "/api/v2/user", Some("invalid"), "", json_media)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/v1/user/loginv2",
            None,
            r#"{"email":"admin@example.test","password":"password"}"#,
            json_media
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/v1/user/loginv2",
            None,
            "email=admin%40example.test&password=wrong",
            form
        )
        .await,
        (
            StatusCode::BAD_REQUEST,
            json!({"response":"Invalid user name/password"})
        )
    );
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/v1/user/login",
            None,
            "email=admin%40example.test&password=wrong",
            form
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let (status, login) = send(
        &app,
        "POST",
        "/api/v1/user/loginv2",
        None,
        "email=admin%40example.test&password=password",
        form,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let token = login["token"].as_str().unwrap();
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/v1/user/login?email=admin%40example.test&password=password",
            None,
            "",
            form
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, validation) = send(
        &app,
        "POST",
        "/api/v1/akunkeuangan",
        Some(token),
        r#"{"name":" ","accountType":1,"lifecycleEntity":{"identActivationType":1}}"#,
        json_media,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(validation, json!({"response":"'Name' is mandatory."}));
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/v1/akunkeuangan",
            Some(token),
            r#"{"lifecycleEntity":[]}"#,
            json_media
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (status,created) = send(&app,"POST","/api/v1/akunkeuangan",Some(token),r#"{"ident":9988,"name":"Frontend account","accountType":"1","lifecycleEntity":{"identActivationType":"1"}}"#,json_media).await;
    assert_eq!(status, StatusCode::OK);
    let id = created["id"].as_i64().unwrap();
    let (_, fetched) = send(
        &app,
        "GET",
        &format!("/api/v1/akunkeuangan/{id}"),
        Some(token),
        "",
        json_media,
    )
    .await;
    let owner = repo
        .resolve_actor_ident("admin@example.test")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched["idUser"], owner);
    assert_eq!(fetched["activationType"]["active"], true);
    assert_eq!(
        created.as_object().unwrap().keys().collect::<Vec<_>>(),
        fetched.as_object().unwrap().keys().collect::<Vec<_>>()
    );
    assert_eq!(created["id"], created["entityIdent"]);
    let body = json!({"ident":999999,"name":"Updated frontend account","lifecycleEntity":{"identEntity":id,"activationType":{"identActivationType":4}}}).to_string();
    let (status, updated) = send(
        &app,
        "PUT",
        "/api/v1/akunkeuangan",
        Some(token),
        &body,
        json_media,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(updated["id"], id);
    assert_eq!(updated["idUser"], owner);
    assert_eq!(updated["activationType"]["suspended"], true);
    assert_eq!(
        send(
            &app,
            "GET",
            "/api/v2/user/9223372036854770000",
            Some(token),
            "",
            json_media
        )
        .await,
        (StatusCode::OK, Value::Null)
    );
    // A broken DB must fail readiness without revealing SQL/schema details.
    let pool = db.pool().await;
    sqlx::query("DROP TABLE systemprop")
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        send(&app, "GET", "/health/ready", None, "", json_media).await,
        (StatusCode::SERVICE_UNAVAILABLE, json!({"status":"DOWN"}))
    );
    pool.close().await;
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn account_updates_do_not_reveal_accounts_of_other_users() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    for email in ["owner@example.test", "other@example.test"] {
        repo.bootstrap_user(email, "initial-password").await.unwrap();
    }
    let owner = repo.resolve_actor_ident("owner@example.test").await.unwrap().unwrap();
    let created = repo.create_akun_keuangan(account("Account", owner, 0, 1), "owner@example.test").await.unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let token = signed(&repo, "other@example.test").await;
    for id in [created["id"].as_i64().unwrap(), 9_999_999] {
        for activation in [1, 99] {
            let body = json!({"name":"x","lifecycleEntity":{"identEntity":id,"activationType":{"identActivationType":activation}}}).to_string();
            assert_eq!(send(&app, "PUT", "/api/v1/akunkeuangan", Some(&token), &body, "application/json").await.0,
                StatusCode::NOT_FOUND, "{body}");
        }
    }
    drop(app);
    drop(repo);
    db.finish().await;
}

/// Entries of the newest event for `path`, oldest first, as (name, entity, entry).
async fn latest_audit(app: &Router, token: &str, path: &str) -> (Value, Vec<Value>) {
    let jm = "application/json";
    let (status, events) = send(app, "GET", &format!("/event/events?eventName={path}&limit=1"), Some(token), "", jm).await;
    assert_eq!(status, StatusCode::OK, "{events}");
    let event = events[0].clone();
    let (status, entries) = send(app, "GET", &format!("/event/evententries?eventId={}", event["id"].as_str().unwrap()), Some(token), "", jm).await;
    assert_eq!(status, StatusCode::OK, "{entries}");
    let mut entries = entries.as_array().unwrap().clone();
    entries.reverse();
    (event, entries)
}
fn audit_names(entries: &[Value]) -> Vec<(&str, &str)> {
    entries.iter().map(|e| (e["name"].as_str().unwrap(), e["entityName"].as_str().unwrap())).collect()
}

/// Every change and login must be found through the API, in the Java format,
/// and must never contain credentials.
#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn changes_and_logins_are_audited_and_can_be_queried() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    let pool = db.pool().await;
    let email = "audit-admin@example.test";
    repo.bootstrap_user(email, "initial-password").await.unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let admin = signed(&repo, email).await;
    let (jm, form) = ("application/json", "application/x-www-form-urlencoded");
    let call = |method: &'static str, path: String, body: Value| {
        let (app, admin) = (app.clone(), admin.clone());
        async move {
            let body = if body.is_null() { String::new() } else { body.to_string() };
            let (status, value) = send(&app, method, &path, Some(&admin), &body, jm).await;
            assert_eq!(status, StatusCode::OK, "{method} {path}: {value}");
            value
        }
    };

    // Bootstrap runs outside a request.
    let system = call("GET", "/event/events?eventType=SYSTEM_EVENT".into(), Value::Null).await;
    assert!(!system.as_array().unwrap().is_empty());
    assert!(system.as_array().unwrap().iter().all(|e| e["name"] == "SYSTEM" && e.get("userName").is_none()));

    // Accounts: master and revision rows, as the Java persister registers them.
    let accounts = "/api/v1/akunkeuangan";
    call("POST", accounts.into(), json!({"name":"Dompet","description":"Tunai","accountType":1,
        "lifecycleEntity":{"identActivationType":1}})).await;
    let account = repo.fetch_akun_keuangan_by_email(email).await.unwrap()[0]["id"].as_i64().unwrap();
    let (event, entries) = latest_audit(&app, &admin, accounts).await;
    assert_eq!(event.as_object().unwrap().keys().collect::<Vec<_>>(),
        ["id", "name", "type", "userName", "participantMainId", "timeStamp", "nanoSecondsOnTimestamp"]);
    assert_eq!((&event["name"], &event["type"]), (&json!(accounts), &json!("WEB_REQUEST")));
    assert_eq!((&event["userName"], &event["participantMainId"]),
        (&json!("AKN/AUDIT-ADMIN@EXAMPLE.TEST"), &json!("AKN/AUDIT-ADMIN@EXAMPLE.TEST")));
    assert_eq!(audit_names(&entries), [("CREATED", "AkunKeuangan"), ("CREATED", "AkunKeuangan")]);
    let revision = entries[1]["entityId"].clone();
    assert_eq!((&entries[0]["entityId"], &entries[0]["masterId"], &entries[0]["revisionId"]), (&json!(account), &json!(0), &revision));
    assert_eq!((&entries[1]["masterId"], &entries[1]["revisionId"]), (&json!(account), &json!(0)));
    let data: Value = serde_json::from_str(entries[0]["data"].as_str().unwrap()).unwrap();
    assert_eq!((&data["name"], &data["description"], &data["saldo"]), (&json!("Dompet"), &json!("Tunai"), &json!("0")));
    // Longer than 90 characters or not, the API returns readable data.
    let long: Vec<(Option<String>, Option<Vec<u8>>)> = sqlx::query_as("SELECT entrydata,compressedentrydata FROM auditevententry WHERE entityname='AkunKeuangan'")
        .fetch_all(&pool).await.unwrap();
    assert!(long.iter().all(|(plain, packed)| plain.is_some() != packed.is_some()), "{long:?}");

    let category_path = "/api/v1/category";
    call("POST", category_path.into(), json!({"category_name":"Gaji","category_type":1,"akunKeuangan":{"id":account}})).await;
    let category = repo.fetch_categories(account, email).await.unwrap()[0]["id"].as_i64().unwrap();
    let (_, entries) = latest_audit(&app, &admin, category_path).await;
    assert_eq!(audit_names(&entries), [("CREATED", "Category")]);
    assert_eq!(serde_json::from_str::<Value>(entries[0]["data"].as_str().unwrap()).unwrap(),
        json!({"category_name":"Gaji","category_type":"1"}));

    let transactions = "/api/v1/transaksikeuangan";
    let mut body = json!({"name":"Gaji Desember","description":"catatan ".repeat(20),"idAkunKeuangan":account,"jenis":1,
        "nominal":150000.50,"category":{"id":category},"transactionDate":"2026-12-01T01:00:00.000Z"});
    call("POST", transactions.into(), body.clone()).await;
    let transaction = repo.fetch_transaksi_by_akun(account, email).await.unwrap()[0]["id"].as_i64().unwrap();
    let (_, entries) = latest_audit(&app, &admin, transactions).await;
    assert_eq!(audit_names(&entries), [("CREATED", "TransaksiKeuangan")]);
    assert!(entries[0]["compressedData"].is_array(), "long data is stored compressed");
    let data: Value = serde_json::from_str(entries[0]["data"].as_str().unwrap()).unwrap();
    assert_eq!((&data["name"], &data["nominal"]), (&json!("Gaji Desember"), &json!("150000.5")));
    assert!(data["transactionDate"].as_str().unwrap().ends_with(":00:00.0"), "{data}");
    body["id"] = json!(transaction);
    body["nominal"] = json!(90000);
    call("PUT", transactions.into(), body.clone()).await;
    let (_, entries) = latest_audit(&app, &admin, transactions).await;
    assert_eq!(audit_names(&entries), [("UPDATED", "TransaksiKeuangan")]);

    call("PUT", accounts.into(), json!({"name":"Dompet 2","lifecycleEntity":{"identEntity":account,"identActivationType":1}})).await;
    let (_, entries) = latest_audit(&app, &admin, accounts).await;
    assert_eq!(audit_names(&entries), [("CREATED", "AkunKeuangan"), ("UPDATED", "AkunKeuangan"), ("UPDATED", "AkunKeuangan")]);
    assert_eq!((&entries[1]["entityId"], &entries[2]["entityId"]), (&revision, &json!(account)));
    let data: Value = serde_json::from_str(entries[2]["data"].as_str().unwrap()).unwrap();
    assert_eq!((&data["name"], &data["saldo"]), (&json!("Dompet 2"), &json!("90000")));

    // A rejected change must not leave an entry.
    let count = || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM auditevententry").fetch_one(&pool);
    let before = count().await.unwrap();
    assert_eq!(send(&app, "DELETE", &format!("{accounts}/{account}"), Some(&admin), "", jm).await.0, StatusCode::CONFLICT);
    body["description"] = json!("x".repeat(4_001));
    assert_eq!(send(&app, "PUT", transactions, Some(&admin), &body.to_string(), jm).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(count().await.unwrap(), before);

    // Users, password changes, roles and profiles.
    let created = call("POST", "/api/v2/user".into(), json!({"email":"member@example.test","name":"Member","username":"member",
        "password":"member-password","lifecycleEntity":{"identActivationType":1}})).await;
    let member = created["ident"].as_i64().unwrap();
    let (_, entries) = latest_audit(&app, &admin, "/api/v2/user").await;
    assert_eq!(audit_names(&entries), [("CREATED", "User"), ("CREATED", "User")]);
    assert_eq!(serde_json::from_str::<Value>(entries[0]["data"].as_str().unwrap()).unwrap(),
        json!({"Name":"Member","Email":"member@example.test","Username":"member"}));
    call("POST", "/api/v2/user/change-password".into(), json!({"identUser":member,"newPassword":"replacement-password"})).await;
    let (_, entries) = latest_audit(&app, &admin, "/api/v2/user/change-password").await;
    assert_eq!(audit_names(&entries), [("CREATED", "User"), ("UPDATED", "User"), ("UPDATED", "User")]);
    let (status, role) = send(&app, "POST", "/api/v2/user/create-user-role", Some(&admin),
        "shortname=STAFF&name=Staff&activationStatus=Active", form).await;
    assert_eq!(status, StatusCode::OK, "{role}");
    let (_, entries) = latest_audit(&app, &admin, "/api/v2/user/create-user-role").await;
    assert_eq!(audit_names(&entries), [("CREATED", "UserRole")]);
    assert_eq!(entries[0]["businessIdentifier"], "STAFF");

    // Deletes.
    for (path, id, entity) in [(transactions, transaction, "TransaksiKeuangan"), (category_path, category, "Category"),
        (accounts, account, "AkunKeuangan"), ("/api/v2/user", member, "User")] {
        let path = format!("{path}/{id}");
        assert!(send(&app, "DELETE", &path, Some(&admin), "", jm).await.0.is_success(), "{path}");
        let (_, entries) = latest_audit(&app, &admin, &path).await;
        assert_eq!(audit_names(&entries), [("DELETED", entity)]);
        assert_eq!((&entries[0]["data"], &entries[0]["entityId"]), (&json!("DELETED"), &json!(id)));
    }

    // Login: success, wrong password and an address without an account.
    for (path, address, password, names, user) in [
        ("/api/v1/user/login", "audit-admin%40example.test", "initial-password", "RESULT", Some("AKN/AUDIT-ADMIN@EXAMPLE.TEST")),
        ("/api/v1/user/loginv2", "audit-admin%40example.test", "wrong-password", "ERROR", Some("AKN/AUDIT-ADMIN@EXAMPLE.TEST")),
        ("/api/v1/user/loginv2", "typed-secret", "wrong-password", "ERROR", None),
    ] {
        send(&app, "POST", path, None, &format!("email={address}&password={password}"), form).await;
        let (event, entries) = latest_audit(&app, &admin, path).await;
        assert_eq!(event["name"], path);
        assert_eq!(event.get("userName").and_then(Value::as_str), user);
        assert_eq!(audit_names(&entries), [(names, "User")]);
    }

    // Filters. A time without an escaped "+" also works.
    let found = |query: &'static str| call("GET", format!("/event/events?{query}"), Value::Null);
    assert_eq!(found("entryName=DELETED").await.as_array().unwrap().len(), 4);
    assert_eq!(found("entryName=DELETED&entityType=category&userId=audit-admin").await.as_array().unwrap().len(), 1);
    assert_eq!(found("entryName=ERROR,RESULT&eventType=WEB_REQUEST").await.as_array().unwrap().len(), 3);
    assert_eq!(found("entryBusinessId=STAFF").await.as_array().unwrap().len(), 1);
    assert_eq!(found("userId=nobody").await, json!([]));
    assert_eq!(found("to=2026-01-01T00:00:00+07:00").await, json!([]));
    assert!(found("from=2026-01-01T00:00:00%2B07:00").await.as_array().unwrap().len() > 10);
    // Blank parameters, as the Java client had to send them, mean "no filter".
    assert!(found("eventId=&userId=&from=&to=&eventType=&entryName=&limit=5").await.as_array().unwrap().len() == 5);
    for query in ["limit=x", "from=yesterday", "eventType=x", "entryName=%27%3B--"] {
        assert_eq!(send(&app, "GET", &format!("/event/events?{query}"), Some(&admin), "", jm).await.0, StatusCode::BAD_REQUEST, "{query}");
    }
    let (status, body) = send(&app, "GET", "/event/events?limit=100001", Some(&admin), "", jm).await;
    assert_eq!((status, body), (StatusCode::BAD_REQUEST,
        json!({"response":"You can request no more than 100000 entries. Change your limit parameter."})));

    // Only administrators may read the trail.
    repo.create_user(UsersRequest { email: Some("plain@example.test".into()), name: Some("Plain".into()), username: Some("plain".into()),
        password: Some("plain-password".into()), lifecycle_entity: Some(json!({"activationType":{"identActivationType":1}})),
        ..Default::default() }).await.unwrap();
    let plain = signed(&repo, "plain@example.test").await;
    for path in ["/event/events", "/event/evententries?eventId=x", "/event/eventtypes", "/event/evententrynames"] {
        assert_eq!(send(&app, "GET", path, Some(&plain), "", jm).await.0, StatusCode::NOT_ACCEPTABLE, "{path}");
    }

    // No credential, hash or mistyped login address anywhere in the trail.
    let hashes: Vec<String> = sqlx::query_scalar("SELECT pwd FROM users WHERE pwd IS NOT NULL").fetch_all(&pool).await.unwrap();
    assert!(!hashes.is_empty());
    let ids: Vec<String> = sqlx::query_scalar("SELECT eventid FROM auditevent").fetch_all(&pool).await.unwrap();
    let mut trail = found("limit=1000").await.to_string();
    for id in ids { trail += &call("GET", format!("/event/evententries?eventId={id}"), Value::Null).await.to_string(); }
    for secret in ["initial-password", "member-password", "replacement-password", "wrong-password", "plain-password", "typed-secret", "argon2"]
        .into_iter().chain(hashes.iter().map(String::as_str)) {
        assert!(!trail.to_lowercase().contains(&secret.to_lowercase()), "credential in audit trail");
    }
    pool.close().await;
    drop(app);
    drop(repo);
    db.finish().await;
}

#[tokio::test]
#[ignore = "disposable PostgreSQL required"]
async fn http_finance_and_user_archive_respect_ownership_permissions_and_json() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    repo.bootstrap_user("admin@example.test", "initial")
        .await
        .unwrap();
    let app = router(Arc::new(AppState {
        repo: repo.clone(),
        security_key: auth::SecurityKey::Test,
    }));
    let admin = signed(&repo,"admin@example.test").await;
    let jm = "application/json";
    let user = json!({"email":"member@example.test","name":"Member","username":"member",
        "password":"initial-password","lifecycleEntity":{"identActivationType":1}});
    let (status, created) = send(
        &app,
        "POST",
        "/api/v2/user",
        Some(&admin),
        &user.to_string(),
        jm,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/v2/user",
            Some(&admin),
            &user.to_string(),
            jm
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let member = signed(&repo,"member@example.test").await;
    let uid = created["ident"].as_i64().unwrap();
    for field in ["password", "salt", "pwdHash"] {
        assert_eq!(created.get(field), Some(&Value::Null));
    }
    let admin_id = repo
        .resolve_actor_ident("admin@example.test")
        .await
        .unwrap()
        .unwrap();
    let admin_path = format!("/api/v2/user/{admin_id}");
    for (method, path, body) in [
        ("PUT", "/api/v2/user", user.to_string()),
        ("DELETE", admin_path.as_str(), String::new()),
        (
            "POST",
            "/api/v2/user/change-password",
            json!({"identUser":admin_id,"newPassword":"other"}).to_string(),
        ),
        ("GET", "/admin", String::new()),
        ("GET", "/api/v1/integration", String::new()),
        ("GET", "/event/evententries?eventId=1", String::new()),
    ] {
        assert_eq!(
            send(&app, method, path, Some(&member), &body, jm).await.0,
            StatusCode::NOT_ACCEPTABLE,
            "{path}"
        );
    }
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/v2/user/create-user-role",
            Some(&member),
            "shortname=STAFF",
            "application/x-www-form-urlencoded"
        )
        .await
        .0,
        StatusCode::NOT_ACCEPTABLE
    );
    assert_eq!(
        send(&app, "DELETE", &admin_path, Some(&admin), "", jm)
            .await
            .0,
        StatusCode::CONFLICT
    );
    let (status, pwd) = send(
        &app,
        "POST",
        "/api/v2/user/change-password",
        Some(&member),
        &json!({"identUser":uid,"newPassword":"changed-password"}).to_string(),
        jm,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    for field in ["password", "salt", "pwdHash"] {
        assert_eq!(pwd.get(field), Some(&Value::Null));
    }
    let account = "/api/v1/akunkeuangan";
    assert_eq!(send(&app,"GET",account,Some(&member),"",jm).await.0,StatusCode::UNAUTHORIZED);
    let (status,login)=send(&app,"POST","/api/v1/user/loginv2",None,
        "email=member%40example.test&password=changed-password","application/x-www-form-urlencoded").await;
    assert_eq!(status,StatusCode::OK);
    let member=login["token"].as_str().unwrap().to_owned();
    let cat = "/api/v1/category";
    let tk = "/api/v1/transaksikeuangan";
    // Without Initiate, own data can be read but not changed. Nothing is looked up or saved.
    let pool = db.pool().await;
    for level in [None, Some(2)] {
        for function in ["AkunKeuangan", "Category", "Transaction"] {
            if let Some(level) = level { grant(&pool, "member@example.test", function, level).await; }
        }
        for (method, path, body) in [
            ("POST", account.to_string(), r#"{"name":"Test","accountType":1,"lifecycleEntity":{"identActivationType":1}}"#),
            ("PUT", account.to_string(), r#"{"id":1,"name":"Test"}"#), ("DELETE", format!("{account}/1"), ""),
            ("POST", cat.to_string(), r#"{"category_name":"C","category_type":1,"akunKeuangan":{"id":1}}"#),
            ("PUT", cat.to_string(), r#"{"id":1,"category_name":"C","category_type":1,"akunKeuangan":{"id":1}}"#), ("DELETE", format!("{cat}/1"), ""),
            ("POST", tk.to_string(), "{}"), ("PUT", tk.to_string(), "{}"), ("DELETE", format!("{tk}/1"), ""),
        ] {
            let (status, denied) = send(&app, method, &path, Some(&member), body, jm).await;
            assert_eq!(status, StatusCode::NOT_ACCEPTABLE, "{method} {path}: {denied}");
        }
        assert_eq!(send(&app, "GET", account, Some(&member), "", jm).await.0, StatusCode::OK);
    }
    assert_eq!(sqlx::query_scalar::<_, i64>("SELECT count(*) FROM akunkeuangan").fetch_one(&pool).await.unwrap(), 0);
    // Each function opens only its own data.
    grant(&pool, "member@example.test", "Category", 3).await;
    assert_eq!(send(&app, "POST", account, Some(&member), r#"{"name":"Test","accountType":1}"#, jm).await.0, StatusCode::NOT_ACCEPTABLE);
    assert_eq!(send(&app, "DELETE", &format!("{cat}/1"), Some(&member), "", jm).await.0, StatusCode::NOT_FOUND);
    for function in ["AkunKeuangan", "Transaction"] { grant(&pool, "member@example.test", function, 3).await; }
    pool.close().await;
    let (status, a) = send(
        &app,
        "POST",
        account,
        Some(&member),
        r#"{"name":"Test","accountType":1,"lifecycleEntity":{"identActivationType":1}}"#,
        jm,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{a}");
    let aid = a["id"].as_i64().unwrap();
    let ap = format!("{account}/{aid}");
    let up = format!("/api/v2/user/{uid}");
    assert_eq!(
        send(&app, "DELETE", &up, Some(&admin), "", jm).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        send(&app, "GET", &ap, Some(&admin), "", jm).await,
        (StatusCode::OK, Value::Null)
    );
    let (_, other) = send(
        &app,
        "POST",
        account,
        Some(&admin),
        r#"{"name":"Other","accountType":1,"lifecycleEntity":{"identActivationType":1}}"#,
        jm,
    )
    .await;
    let other_id = other["id"].as_i64().unwrap();
    let mut category = json!({"category_name":"Books","category_type":1,"akunKeuangan":{"id":aid}});
    assert_eq!(
        send(&app, "POST", cat, Some(&admin), &category.to_string(), jm)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let (status, c) = send(&app, "POST", cat, Some(&member), &category.to_string(), jm).await;
    assert_eq!(status, StatusCode::OK, "{c}");
    let cid = c["id"].as_i64().unwrap();
    category["id"] = json!(cid);
    category["category_name"] = json!("Updated");
    let mut moved = category.clone();
    moved["akunKeuangan"]["id"] = json!(other_id);
    assert_eq!(
        send(&app, "PUT", cat, Some(&admin), &moved.to_string(), jm)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(
            &app,
            "POST",
            tk,
            Some(&admin),
            &json!({"name":"Other","idAkunKeuangan":other_id,
        "category":{"id":cid},"nominal":10})
            .to_string(),
            jm
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let mut transaction = json!({"name":"Payment","idAkunKeuangan":aid,"category":{"id":cid},"jenis":2,"nominal":12.5});
    let (status, t) = send(
        &app,
        "POST",
        tk,
        Some(&member),
        &transaction.to_string(),
        jm,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{t}");
    let tid = t["id"].as_i64().unwrap();
    transaction["id"] = json!(tid);
    transaction["nominal"] = json!(25);
    for (path, body) in [
        (cat, category),
        (tk, transaction),
        (
            account,
            json!({"name":"New","lifecycleEntity":{"identEntity":aid,"identActivationType":1}}),
        ),
    ] {
        assert_eq!(
            send(&app, "PUT", path, Some(&admin), &body.to_string(), jm)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send(&app, "PUT", path, Some(&member), &body.to_string(), jm)
                .await
                .0,
            StatusCode::OK,
            "{path}"
        );
    }
    let cp = format!("{cat}/{cid}");
    let tp = format!("{tk}/{tid}");
    for path in [&ap, &cp] {
        assert_eq!(
            send(&app, "DELETE", path, Some(&member), "", jm).await.0,
            StatusCode::CONFLICT
        );
    }
    let cd = format!("{cat}/detail?idAkun={aid}&idC={cid}");
    let td = format!("{tk}/detail?idAkun={aid}&idTk={tid}");
    assert_eq!(
        send(&app, "GET", &cd, Some(&member), "", jm).await.1["category_name"],
        "Updated"
    );
    assert_eq!(
        send(&app, "GET", &td, Some(&member), "", jm).await.1["data"]["nominal"],
        25
    );
    for path in [&tp, &cp, &ap] {
        assert_eq!(
            send(&app, "DELETE", path, Some(&admin), "", jm).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            send(&app, "DELETE", path, Some(&member), "", jm).await,
            (StatusCode::OK, json!(true)),
            "{path}"
        );
        assert_eq!(
            send(&app, "DELETE", path, Some(&member), "", jm).await.0,
            StatusCode::NOT_FOUND
        );
    }
    for path in [&cd, &td] {
        assert_eq!(
            send(&app, "GET", path, Some(&member), "", jm).await.0,
            StatusCode::NOT_FOUND
        );
    }
    for path in [
        account.to_string(),
        format!("{cat}/lists?idAkun={aid}"),
        format!("{tk}/lists?idAkun={aid}"),
    ] {
        assert_eq!(
            send(&app, "GET", &path, Some(&member), "", jm).await.1["data"],
            json!([])
        );
    }
    assert_eq!(
        send(&app, "DELETE", &up, Some(&admin), "", jm).await,
        (StatusCode::OK, json!(true))
    );
    assert_eq!(
        send(&app, "DELETE", &up, Some(&admin), "", jm).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, "GET", account, Some(&member), "", jm).await.0,
        StatusCode::UNAUTHORIZED
    );
    assert!(!repo
        .authenticate_user_v2("member@example.test", "changed")
        .await
        .unwrap());
    assert!(!repo
        .authenticate_user_by_email("member@example.test", "changed")
        .await
        .unwrap());
    assert_eq!(
        send(&app, "GET", "/api/v2/user", Some(&admin), "", jm)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        1
    );
    drop(app);
    drop(repo);
    db.finish().await;
}

/// Balance, income and expense of an account as the apps see them.
async fn figures(app: &Router, token: &str, account: i64) -> (f64, f64, f64, i64) {
    let jm = "application/json";
    let (_, list) = send(app, "GET", &format!("/api/v1/transaksikeuangan/lists?idAkun={account}&limit=50"), Some(token), "", jm).await;
    let (_, report) = send(app, "GET", &format!("/api/v1/transaksikeuangan/report?idAkun={account}"), Some(token), "", jm).await;
    let (_, one) = send(app, "GET", &format!("/api/v1/akunkeuangan/{account}"), Some(token), "", jm).await;
    let (income, expense) = (list["summary"]["income"].as_f64().unwrap(), list["summary"]["expense"].as_f64().unwrap());
    assert_eq!((report["data"]["income"].as_f64(), report["data"]["expense"].as_f64()), (Some(income), Some(expense)), "{list} {report}");
    if !report["data"]["closing_balance"].is_null() {
        assert_eq!(report["data"]["closing_balance"], one["saldo"], "{one} {report}");
    }
    (one["saldo"].as_f64().unwrap_or(0.0), income, expense, list["pagination"]["total"].as_i64().unwrap())
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn transfers_move_both_balances_without_counting_as_income_or_expense() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    let pool = db.pool().await;
    let (email, other) = ("transfer@example.test", "stranger@example.test");
    for user in [email, other] {
        repo.bootstrap_user(user, "isolated-secret").await.unwrap();
    }
    sqlx::query("DELETE FROM useraccountpermissionprofile WHERE user_id=(SELECT id FROM users WHERE email=$1 AND ident_master IS NULL)")
        .bind(other).execute(&pool).await.unwrap();
    grant(&pool, other, "Transaction", 2).await;
    let mut accounts = Vec::new();
    for (name, user) in [("Bank", email), ("Dompet", email), ("Asing", other)] {
        let owner = repo.resolve_actor_ident(user).await.unwrap().unwrap();
        accounts.push(repo.create_akun_keuangan(account(name, owner, 0, 1), user).await.unwrap()["id"].as_i64().unwrap());
    }
    let (bank, wallet, foreign) = (accounts[0], accounts[1], accounts[2]);
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let (mine, theirs) = (signed(&repo, email).await, signed(&repo, other).await);
    let (path, tk, jm) = ("/api/v1/transfer", "/api/v1/transaksikeuangan", "application/json");
    let income = json!({"name":"Gaji","idAkunKeuangan":bank,"jenis":1,"nominal":1000,"transactionDate":"2026-12-01T01:00:00"});
    assert_eq!(send(&app, "POST", tk, Some(&mine), &income.to_string(), jm).await.0, StatusCode::OK);

    let request = |from: i64, to: i64, extra: Value| {
        let mut body = json!({"requestId":"7b0f8e0e-2f3c-4a55-9d0e-0f0a4a0c1b11","fromAccount":from,"toAccount":to,"nominal":250.5,
            "fee":2.5,"description":"Uang jajan","transactionDate":"2026-12-02T03:00:00"});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        body.to_string()
    };
    for (body, status) in [
        (request(bank, bank, json!({})), StatusCode::BAD_REQUEST),
        (request(bank, wallet, json!({"nominal":0})), StatusCode::BAD_REQUEST),
        (request(bank, wallet, json!({"nominal":-5})), StatusCode::BAD_REQUEST),
        (request(bank, wallet, json!({"fee":-1})), StatusCode::BAD_REQUEST),
        (request(bank, wallet, json!({"nominal":null})), StatusCode::BAD_REQUEST),
        (request(bank, wallet, json!({"transactionDate":null})), StatusCode::BAD_REQUEST),
        (request(bank, wallet, json!({"requestId":"bukan-uuid"})), StatusCode::BAD_REQUEST),
        (request(bank, foreign, json!({})), StatusCode::NOT_FOUND),
        (request(foreign, bank, json!({})), StatusCode::NOT_FOUND),
        (request(bank, 999_999, json!({})), StatusCode::NOT_FOUND),
    ] {
        assert_eq!(send(&app, "POST", path, Some(&mine), &body, jm).await.0, status, "{body}");
    }
    assert_eq!(send(&app, "POST", path, Some(&theirs), &request(foreign, bank, json!({})), jm).await.0, StatusCode::NOT_ACCEPTABLE);
    assert_eq!(figures(&app, &mine, bank).await, (1000.0, 1000.0, 0.0, 1));

    let (status, saved) = send(&app, "POST", path, Some(&mine), &request(bank, wallet, json!({})), jm).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!((&saved["from"]["name"], &saved["to"]["name"], &saved["fee"]["nominal"]), (&json!("Transfer ke Dompet"), &json!("Transfer dari Bank"), &json!(2.5)));
    // Only the fee is an expense, and sending the same request again changes nothing.
    assert_eq!(send(&app, "POST", path, Some(&mine), &request(bank, wallet, json!({})), jm).await.0, StatusCode::CONFLICT);
    assert_eq!(figures(&app, &mine, bank).await, (747.0, 1000.0, 2.5, 3));
    assert_eq!(figures(&app, &mine, wallet).await, (250.5, 0.0, 0.0, 1));
    let (_, overview) = send(&app, "GET", &format!("{tk}/overview?idAkun={wallet}&date_to=2026-12-31"), Some(&mine), "", jm).await;
    assert_eq!(overview["data"]["month"]["categories"], json!([]));
    // The balance per day follows the transfer, although it is no income or expense.
    for (id, opening, days, moved) in [(bank, 0.0, [1000.0, 747.0, 747.0], -250.5), (wallet, 0.0, [0.0, 250.5, 250.5], 250.5)] {
        let uri = format!("{tk}/report?idAkun={id}&date_from=2026-12-01&date_to=2026-12-03");
        let (_, report) = send(&app, "GET", &uri, Some(&mine), "", jm).await;
        let report = &report["data"];
        let balance: Vec<_> = report["buckets"].as_array().unwrap().iter().map(|bucket| bucket["balance"].as_f64().unwrap()).collect();
        assert_eq!((report["opening_balance"].as_f64(), balance.as_slice(), report["transfer_net"].as_f64()), (Some(opening), days.as_slice(), Some(moved)));
        assert_eq!(report["closing_balance"].as_f64(), Some(days[2]));
    }

    // Both sides name the other account, in every list and in the detail.
    let received = saved["to"]["id"].as_i64().unwrap();
    let expected = json!({"id": saved["id"], "account": {"id": bank, "name": "Bank"}});
    for uri in [format!("{tk}/lists?idAkun={wallet}"), format!("{tk}/lists?idAkun={wallet}&limit=5")] {
        assert_eq!(send(&app, "GET", &uri, Some(&mine), "", jm).await.1["data"][0]["transfer"], expected);
    }
    let (_, detail) = send(&app, "GET", &format!("{tk}/detail?idAkun={wallet}&idTk={received}"), Some(&mine), "", jm).await;
    assert_eq!(detail["data"]["transfer"], expected);
    let fee = format!("{tk}/detail?idAkun={bank}&idTk={}", saved["fee"]["id"]);
    assert!(send(&app, "GET", &fee, Some(&mine), "", jm).await.1["data"].get("transfer").is_none());

    // One side cannot be edited alone; deleting either one removes both.
    let mut edited = saved["to"].clone();
    edited["nominal"] = json!(1);
    assert_eq!(send(&app, "PUT", tk, Some(&mine), &edited.to_string(), jm).await.0, StatusCode::CONFLICT);
    assert_eq!(send(&app, "DELETE", &format!("{tk}/{received}"), Some(&mine), "", jm).await.0, StatusCode::OK);
    assert_eq!(figures(&app, &mine, bank).await, (997.5, 1000.0, 2.5, 2));
    assert_eq!(figures(&app, &mine, wallet).await, (0.0, 0.0, 0.0, 0));
    let deleted: i64 = sqlx::query_scalar("SELECT count(*) FROM auditevententry WHERE entryname='DELETED' AND entityname LIKE '%TransaksiKeuangan%'")
        .fetch_one(&pool).await.unwrap();
    assert_eq!(deleted, 2);
    let (status, plain) = send(&app, "POST", path, Some(&mine), &request(wallet, bank, json!({"requestId":null,"fee":0})), jm).await;
    assert_eq!((status, &plain["fee"]), (StatusCode::OK, &Value::Null));
    pool.close().await;
    drop((app, repo));
    db.finish().await;
}

#[tokio::test]
#[ignore = "requires TEST_DATABASE_URL"]
async fn budgets_report_spending_of_the_current_period() {
    let db = TestDb::new().await;
    let repo = Arc::new(db.repo().await);
    let pool = db.pool().await;
    let (email, other) = ("budget@example.test", "stranger@example.test");
    let mut accounts = Vec::new();
    for user in [email, other] {
        repo.bootstrap_user(user, "isolated-secret").await.unwrap();
        let owner = repo.resolve_actor_ident(user).await.unwrap().unwrap();
        accounts.push(repo.create_akun_keuangan(account("Dompet", owner, 0, 1), user).await.unwrap()["id"].as_i64().unwrap());
    }
    let (wallet, foreign) = (accounts[0], accounts[1]);
    sqlx::query("INSERT INTO category(id,category_name,category_type,id_akuntransaksi) VALUES (1,'Kuliner',2,$1),(2,'Gaji',1,$1),(3,'Parkir',2,$1),(4,'Asing',2,$2)")
        .bind(wallet).bind(foreign).execute(&pool).await.unwrap();
    // 10 December 2026 is a Thursday; its week runs from 7 to 13 December.
    sqlx::query("INSERT INTO transaksikeuangan(name,id_akuntransaksi,category_id,jenis,nominal,transaksi_date) SELECT 't',$1,c,j,n,d::timestamp FROM (VALUES
        (1,2,999,'2026-11-30 12:00'),(1,2,300,'2026-12-01 12:00'),(1,2,100,'2026-12-08 12:00'),(1,2,50,'2026-12-20 12:00'),
        (3,2,40,'2026-12-10 12:00'),(2,1,5000,'2026-12-01 12:00'),(1,2,7,'2027-01-01 12:00')) v(c,j,n,d)").bind(wallet).execute(&pool).await.unwrap();
    let app = router(Arc::new(AppState { repo: repo.clone(), security_key: auth::SecurityKey::Test }));
    let (mine, theirs) = (signed(&repo, email).await, signed(&repo, other).await);
    let (path, jm) = ("/api/v1/budget", "application/json");
    for (body, status) in [
        (json!({"idAkun":wallet,"amount":0}), StatusCode::BAD_REQUEST),
        (json!({"idAkun":wallet}), StatusCode::BAD_REQUEST),
        (json!({"idAkun":wallet,"amount":10,"period":"year"}), StatusCode::BAD_REQUEST),
        (json!({"idAkun":wallet,"amount":10,"category_id":2}), StatusCode::BAD_REQUEST),
        (json!({"idAkun":wallet,"amount":10,"category_id":4}), StatusCode::NOT_FOUND),
        (json!({"idAkun":foreign,"amount":10}), StatusCode::NOT_FOUND),
        (json!({"amount":10}), StatusCode::BAD_REQUEST),
        (json!({"idAkun":wallet,"amount":2000}), StatusCode::OK),
        (json!({"idAkun":wallet,"amount":500,"category_id":1,"period":"month"}), StatusCode::OK),
        (json!({"idAkun":wallet,"amount":500,"category_id":1}), StatusCode::CONFLICT),
        (json!({"idAkun":wallet,"amount":80,"category_id":1,"period":"week"}), StatusCode::OK),
    ] {
        assert_eq!(send(&app, "POST", path, Some(&mine), &body.to_string(), jm).await.0, status, "{body}");
    }
    let uri = format!("{path}?idAkun={wallet}&date=2026-12-10");
    let (_, body) = send(&app, "GET", &uri, Some(&mine), "", jm).await;
    let row = |index: usize| {
        let row = &body["data"][index];
        let number = |name: &str| row[name].as_f64().unwrap();
        ((row["category_name"].as_str(), row["period"].as_str().unwrap(), row["date_from"].as_str().unwrap(), row["date_to"].as_str().unwrap(), row["days_left"].as_i64().unwrap()),
         ["amount", "spent", "remaining", "daily_average", "projected", "recommended_daily"].map(number))
    };
    assert_eq!(body["data"].as_array().unwrap().len(), 3, "{body}");
    assert_eq!(row(0), ((None, "month", "2026-12-01", "2026-12-31", 22), [2000.0, 490.0, 1510.0, 44.0, 1364.0, 68.64]));
    assert_eq!(row(1), ((Some("Kuliner"), "month", "2026-12-01", "2026-12-31", 22), [500.0, 450.0, 50.0, 40.0, 1240.0, 2.27]));
    // Overspent: nothing is left to spend on the remaining days.
    assert_eq!(row(2), ((Some("Kuliner"), "week", "2026-12-07", "2026-12-13", 4), [80.0, 100.0, -20.0, 25.0, 175.0, 0.0]));
    assert_eq!(send(&app, "GET", &format!("{path}?idAkun={wallet}&date=2026-02-30"), Some(&mine), "", jm).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&app, "GET", path, Some(&mine), "", jm).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&app, "GET", &uri, Some(&theirs), "", jm).await.1["data"], json!([]));

    let id = body["data"][1]["id"].as_i64().unwrap();
    let change = |id: i64, extra: Value| {
        let mut body = json!({"id":id,"idAkun":wallet,"amount":900,"category_id":3});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        body.to_string()
    };
    assert_eq!(send(&app, "PUT", path, Some(&theirs), &change(id, json!({"idAkun":foreign,"category_id":4})), jm).await.0, StatusCode::NOT_FOUND);
    assert_eq!(send(&app, "PUT", path, Some(&mine), &change(0, json!({})), jm).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(send(&app, "PUT", path, Some(&mine), &change(id, json!({"category_id":null})), jm).await.0, StatusCode::CONFLICT);
    assert_eq!(send(&app, "PUT", path, Some(&mine), &change(id, json!({})), jm).await.0, StatusCode::OK);
    let (_, body) = send(&app, "GET", &uri, Some(&mine), "", jm).await;
    assert_eq!((&body["data"][1]["category_name"], &body["data"][1]["amount"], &body["data"][1]["spent"]), (&json!("Parkir"), &json!(900), &json!(40)));
    // Budgets end with their category; a deleted one can be created again.
    assert_eq!(send(&app, "DELETE", &format!("{path}/{id}"), Some(&theirs), "", jm).await.0, StatusCode::NOT_FOUND);
    sqlx::query("UPDATE transaksikeuangan SET archived_at=now() WHERE category_id=3").execute(&pool).await.unwrap();
    assert_eq!(send(&app, "DELETE", "/api/v1/category/3", Some(&mine), "", jm).await.0, StatusCode::OK);
    assert_eq!(send(&app, "DELETE", &format!("{path}/{id}"), Some(&mine), "", jm).await.0, StatusCode::NOT_FOUND);
    let total = body["data"][0]["id"].as_i64().unwrap();
    assert_eq!(send(&app, "DELETE", &format!("{path}/{total}"), Some(&mine), "", jm).await.0, StatusCode::OK);
    assert_eq!(send(&app, "POST", path, Some(&mine), &json!({"idAkun":wallet,"amount":1}).to_string(), jm).await.0, StatusCode::OK);
    let entries: Vec<(String, i64)> = sqlx::query_as("SELECT entryname,count(*) FROM auditevententry WHERE entityname LIKE '%Budget%' GROUP BY 1 ORDER BY 1")
        .fetch_all(&pool).await.unwrap();
    assert_eq!(entries, [("CREATED".to_string(), 4), ("DELETED".to_string(), 2), ("UPDATED".to_string(), 1)]);
    pool.close().await;
    drop((app, repo));
    db.finish().await;
}
