//! Routes — meniru perilaku controller lama per endpoint.
//! Setiap handler mempertahankan: path, method, params, response shape, status code.

use crate::api::errors;
use crate::models::*;
use crate::db::finance::Change;
use crate::db::list_query::{List, ListQuery, Listing};
use crate::AppState;
use crate::api::auth_middleware::AuthUser;
use axum::extract::{Extension, Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Arc;

type S = Arc<AppState>;

// ---------------------------------------------------------------------------
// SecurityController — base /api/v1/user, permitAll
// ---------------------------------------------------------------------------

/// POST /api/v1/user/login?email=&password=
/// 200: {"token": ...} + header Authorization: Bearer <token>
/// 401: {"error": "Invalid username or password"}
/// Missing params → 400 Whitelabel (Spring default)
pub async fn login(
    Query(mut params): Query<HashMap<String, String>>,
    State(state): State<S>,
    headers: HeaderMap,
    original: axum::extract::OriginalUri,
    peer: Option<Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    form: Result<axum::Form<HashMap<String, String>>, axum::extract::rejection::FormRejection>,
) -> Response {
    if let Ok(axum::Form(form)) = form {
        for (key, value) in form { params.entry(key).or_insert(value); }
    }
    if !params.contains_key("email") || !params.contains_key("password") {
        tracing::warn!(email_present = params.contains_key("email"),
            password_present = params.contains_key("password"),
            "login rejected: missing email/password parameters; use query parameters or application/x-www-form-urlencoded (JSON body is not a login parameter source)");
    }
    // PostgreSQL text cannot hold NUL; reject it here instead of failing the query.
    let Some(email) = params.get("email").filter(|v| !v.contains('\0')) else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/user/login");
    };
    let Some(password) = params.get("password") else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/user/login");
    };

    // Both login versions use the same Argon2id store after migration.
    let client = super::login_limit::client(&headers, peer.map(|v| v.0.0.ip()));
    if !super::login_limit::allow_from(client, email) {
        tracing::warn!("login rejected: rate limited");
        return errors::whitelabel_error(StatusCode::TOO_MANY_REQUESTS, original.0.path());
    }
    let authenticated = match state
        .repo
        .login_session(email, password, false)
        .await {
            Ok(value)=>value,
            Err(error) => {
                errors::log_failure(&error);
                return errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR,"/api/v1/user/login");
            },
        };

    // Same lookup for every outcome; an unknown email leaves the field empty.
    let (target, ()) = tokio::join!(actor_ident(&state, email), audit_login(&state, email, authenticated.is_some()));
    super::request_log::record_id("target_id", target);
    let Some(version) = authenticated else {
        tracing::warn!("login rejected: invalid credentials");
        return errors::login_invalid_credentials();
    };
    super::login_limit::succeeded(client, email);

    // Never include login query parameters in a signed, readable token.
    let issuer = base_uri(&headers);
    let audience = format!("{}{}", base_uri(&headers), original.0.path());
    let now = jiff::Timestamp::now().as_second();

    match crate::auth::session_token(email, &issuer, &audience, &state.security_key, now, &version) {
        Ok(token) => {
            let mut resp = (StatusCode::OK, Json(json!({ "token": token }))).into_response();
            resp.headers_mut().insert(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {}", token)
                    .parse()
                    .unwrap(),
            );
            resp
        }
        Err(_) => {
            tracing::error!("request operation failed");
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/api/v1/user/login")
        },
    }
}

/// A failing audit write is logged; like the Java service it does not block login.
async fn audit_login(state: &S, email: &str, success: bool) {
    if let Err(error) = state.repo.record_login(email, success).await {
        errors::log_failure(&error);
    }
}

/// POST /api/v1/user/loginv2 — kontrak identik dengan /login (auth path berbeda:
/// SessionKernel.login → SHA-256(salt+password) di kolom PWD)
pub async fn loginv2(
    Query(mut params): Query<HashMap<String, String>>,
    State(state): State<S>,
    headers: HeaderMap,
    original: axum::extract::OriginalUri,
    peer: Option<Extension<axum::extract::ConnectInfo<std::net::SocketAddr>>>,
    form: Result<axum::Form<HashMap<String, String>>, axum::extract::rejection::FormRejection>,
) -> Response {
    if let Ok(axum::Form(form)) = form {
        for (key, value) in form { params.entry(key).or_insert(value); }
    }
    if !params.contains_key("email") || !params.contains_key("password") {
        tracing::warn!(email_present = params.contains_key("email"),
            password_present = params.contains_key("password"),
            "login rejected: missing email/password parameters; use query parameters or application/x-www-form-urlencoded (JSON body is not a login parameter source)");
    }
    // PostgreSQL text cannot hold NUL; reject it here instead of failing the query.
    let Some(email) = params.get("email").filter(|v| !v.contains('\0')) else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/user/loginv2");
    };
    let Some(password) = params.get("password") else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/user/loginv2");
    };

    let client = super::login_limit::client(&headers, peer.map(|v| v.0.0.ip()));
    if !super::login_limit::allow_from(client, email) {
        tracing::warn!("login rejected: rate limited");
        return errors::whitelabel_error(StatusCode::TOO_MANY_REQUESTS, original.0.path());
    }
    let authenticated = match state.repo.login_session(email, password, true).await {
        Ok(value)=>value,
        Err(error) => {
            errors::log_failure(&error);
            return errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR,"/api/v1/user/loginv2");
        },
    };
    // Same lookup for every outcome; an unknown email leaves the field empty.
    let (target, ()) = tokio::join!(actor_ident(&state, email), audit_login(&state, email, authenticated.is_some()));
    super::request_log::record_id("target_id", target);
    let Some(version) = authenticated else {
        tracing::warn!("login rejected: invalid credentials");
        // Berbeda dari /login: 400 + {"response": ...}
        return errors::loginv2_invalid_credentials();
    };
    super::login_limit::succeeded(client, email);

    let issuer = base_uri(&headers);
    let audience = format!("{}{}", base_uri(&headers), original.0.path());
    let now = jiff::Timestamp::now().as_second();

    match crate::auth::session_token(email, &issuer, &audience, &state.security_key, now, &version) {
        Ok(token) => {
            let mut resp = (StatusCode::OK, Json(json!({ "token": token }))).into_response();
            resp.headers_mut().insert(
                axum::http::header::AUTHORIZATION,
                format!("Bearer {}", token).parse().unwrap(),
            );
            resp
        }
        Err(_) => {
            tracing::error!("request operation failed");
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/api/v1/user/loginv2")
        },
    }
}

/// POST /api/v1/user/logout → 200 `true`. Tokens carry no session of their own,
/// so this signs the user out on every device.
pub async fn logout(State(state): State<S>, Extension(actor): Extension<AuthUser>) -> Response {
    match state.repo.end_sessions(&actor.0).await {
        Ok(()) => (StatusCode::OK, Json(true)).into_response(),
        Err(error) => super::security::failure(error, "/api/v1/user/logout"),
    }
}

// ---------------------------------------------------------------------------
// UserController — base /api/v2/user (auth)
// ---------------------------------------------------------------------------

/// GET /api/v2/user → 200 Users[] (current Java model DTO).
/// With `page`/`limit`: {"data": Users[], "pagination": {...}}.
pub async fn user_get_all(State(state): State<S>,Extension(actor):Extension<AuthUser>,
    Query(params): Query<HashMap<String, String>>) -> Response {
    if let Err(error)=state.repo.require_function(&actor.0,"UserAccount",2).await {
        return super::security::failure(error,"/api/v2/user");
    }
    let query = match ListQuery::parse(List::Users, &params) {
        Ok(query) => query,
        Err(message) => return errors::invalid_parameter("/api/v2/user", &message),
    };
    match state.repo.fetch_all_user_models().await.and_then(|models| listing(query, models)) {
        Ok(list) if list.extra.is_empty() => Json(json!(list.rows)).into_response(),
        Ok(list) => envelope(json!({ "data": list.rows }), list.extra),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/api/v2/user")
        },
    }
}

/// GET /api/v2/user/{id} → UserPO langsung (body bisa null dengan 200 jika tidak ketemu)
pub async fn user_get_by_id(State(state): State<S>, Extension(actor): Extension<AuthUser>, original: axum::extract::OriginalUri,
    id: Result<Path<i64>, axum::extract::rejection::PathRejection>) -> Response {
    let Ok(Path(id)) = id else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, original.0.path());
    };
    let may_view = state.repo.require_function(&actor.0, "UserAccount", 2).await;
    let privileged = may_view.is_ok();
    if actor_ident(&state, &actor.0).await != Some(id) {
        if let Err(e) = may_view {
            return super::security::failure(e, original.0.path());
        }
    }
    match state.repo.fetch_user_by_id(id).await {
        Ok(Some(user)) if user["revisionState"]["deleted"] == true || !user["identMaster"].is_null() => errors::empty_body(StatusCode::OK),
        Ok(Some(user)) => match state.repo.user_model(user).await {
            Ok(mut model) => {
                // Users without the View level see their own record, not which
                // administrator changed it.
                let editor = &mut model["lifecycleEntity"]["lastUpdateUser"];
                if !privileged && editor["ident"].as_i64() != Some(id) { *editor = serde_json::Value::Null; }
                Json(model).into_response()
            }
            Err(error) => super::security::failure(error, original.0.path()),
        },
        Ok(None) => errors::empty_body(StatusCode::OK),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("/api/v2/user/{}", id))
        },
    }
}

/// POST /api/v2/user → 200 UserPO (dibuat via createMasterAndRevision)
pub async fn user_create(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    let mut user: UsersRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(u) => u,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v2/user"),
    };
    if let Err(error)=state.repo.require_function(&actor.0,"UserAccount",4).await {
        return super::security::failure(error,"/api/v2/user");
    }
    if user.password.as_deref().is_none_or(crate::auth::password_too_short) {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v2/user");
    }
    user.actor_ident=actor_ident(&state,&actor.0).await;
    match state.repo.create_user_model(user).await {
        Ok(created) => {
            super::request_log::record_id("target_id", created["ident"].as_i64());
            Json(created).into_response()
        }
        Err(e) => super::security::failure(e, "/api/v2/user"),
    }
}

/// POST /api/v2/user/change-password → 200 UserPO
pub async fn user_change_password(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    let req: ChangePasswordRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(r) => r,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v2/user/change-password"),
    };
    let path = "/api/v2/user/change-password";
    super::request_log::record_id("target_id", req.ident_user);
    let (Some(id), Some(password)) = (req.ident_user, req.new_password) else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, path);
    };
    if id <= 0 || password.trim().is_empty() {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, path);
    }
    let actor_id = actor_ident(&state, &actor.0).await;
    if actor_id != Some(id) {
        if let Err(e) = state.repo.require_function(&actor.0, "UserAccount", 4).await {
            return super::security::failure(e, path);
        }
    } else {
        // Every change costs Argon2 time that logins of other users wait for.
        if !super::login_limit::allow(&actor.0) {
            return errors::whitelabel_error(StatusCode::TOO_MANY_REQUESTS, path);
        }
        if let Some(response) = reject_current_password(&state, &actor.0, req.current_password.as_deref(), path).await {
            return response;
        }
    }
    if crate::auth::password_too_short(&password) {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, path);
    }
    match state.repo.change_password_as(id, &password, actor_id)
        .await
    {
        Ok(mut updated) => {
            for key in ["password","pwdHash","salt"] {
                if let Some(value) = updated.get_mut(key) { *value = serde_json::Value::Null; }
            }
            Json(updated).into_response()
        }
        Err(e) => super::security::failure(e, path),
    }
}

/// A session alone must not be enough to take over the account. The password is
/// checked whenever it is sent; REQUIRE_CURRENT_PASSWORD=true makes it mandatory.
async fn reject_current_password(state: &S, email: &str, current: Option<&str>, path: &str) -> Option<Response> {
    let Some(current) = current else {
        if crate::config::require_current_password() {
            return Some(errors::whitelabel_error(StatusCode::BAD_REQUEST, path));
        }
        return None;
    };
    match state.repo.login_session(email, current, true).await {
        Ok(Some(_)) => None,
        Ok(None) => Some(errors::whitelabel_error(StatusCode::BAD_REQUEST, path)),
        Err(e) => Some(super::security::failure(e, path)),
    }
}

/// PUT /api/v2/user → 200 UserPO
pub async fn user_update(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    let mut user: UsersRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(u) => u,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v2/user"),
    };
    user.actor_ident=actor_ident(&state,&actor.0).await;
    if let Err(e) = state.repo.require_function(&actor.0, "UserAccount", 4).await {
        return super::security::failure(e, "/api/v2/user");
    }
    // An absent or empty password keeps the stored one.
    if user.password.as_deref().is_some_and(|p| !p.is_empty() && crate::auth::password_too_short(p)) {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v2/user");
    }
    match state.repo.update_user_model(user).await {
        Ok(updated) => {
            super::request_log::record_id("target_id", updated["ident"].as_i64());
            Json(updated).into_response()
        }
        Err(e) => super::security::failure(e, "/api/v2/user"),
    }
}

/// DELETE /api/v2/user/{id} → 200 `true`, atau 404 body kosong jika tidak ditemukan
pub async fn user_delete(State(state): State<S>, Extension(actor): Extension<AuthUser>, original: axum::extract::OriginalUri,
    id: Result<Path<i64>, axum::extract::rejection::PathRejection>) -> Response {
    let Ok(Path(id)) = id else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, original.0.path());
    };
    super::request_log::record_id("target_id", Some(id));
    match state.repo.remove_user(&actor.0, id).await {
        Ok(true) => (StatusCode::OK, Json(true)).into_response(),
        Ok(false) => errors::empty_body(StatusCode::NOT_FOUND),
        Err(e) => super::security::failure(e,original.0.path()),
    }
}

// ---------------------------------------------------------------------------
// AkunKeuanganController — base /api/v1/akunkeuangan (auth)
// ---------------------------------------------------------------------------

/// GET /api/v1/akunkeuangan → {"data": [AkunKeuanganPO...]} (filter by Principal email)
pub async fn akun_get_all(State(state): State<S>, Extension(user): Extension<AuthUser>,
    Query(params): Query<HashMap<String, String>>) -> Response {
    let query = match ListQuery::parse(List::Accounts, &params) {
        Ok(query) => query,
        Err(message) => return errors::invalid_parameter("/api/v1/akunkeuangan", &message),
    };
    let email = user.0;
    match state.repo.fetch_akun_keuangan_by_email(&email).await.and_then(|rows| listing(query, rows)) {
        Ok(list) => envelope(json!({ "data": list.rows }), list.extra),
        Err(e) => {
            super::security::failure(e, "/api/v1/akunkeuangan")
        },
    }
}

/// GET /api/v1/akunkeuangan/{id} → AkunKeuanganPO (hanya pemilik)
pub async fn akun_get_by_id(State(state): State<S>, Extension(actor): Extension<AuthUser>, original: axum::extract::OriginalUri,
    id: Result<Path<i64>, axum::extract::rejection::PathRejection>) -> Response {
    let Ok(Path(id)) = id else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, original.0.path());
    };
    let Some(owner) = actor_ident(&state, &actor.0).await else {
        return errors::empty_body(StatusCode::FORBIDDEN);
    };
    match state.repo.fetch_akun_by_id(id).await {
        Ok(Some(akun)) if akun["idUser"] != owner || !akun["identMaster"].is_null() => errors::empty_body(StatusCode::OK),
        Ok(Some(akun)) => (StatusCode::OK, Json(akun)).into_response(),
        Ok(None) => errors::empty_body(StatusCode::OK),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, &format!("/api/v1/akunkeuangan/{}", id))
        },
    }
}

/// GET /api/v1/akunkeuangan/test → String polos dengan Content-Type: application/xml
/// (TEMUAN: content-type XML tapi body string username — dipertahankan)
/// `X-User-Id` is an addition: Tebby ties chat history to it, so that a reused
/// email does not open the previous owner's conversations.
pub async fn akun_test(State(state): State<S>, Extension(user): Extension<AuthUser>) -> Response {
    let email = user.0;
    let id = actor_ident(&state, &email).await;
    let mut response = (
        StatusCode::OK,
        [(axum::http::header::CONTENT_TYPE, "application/xml;charset=UTF-8")],
        email,
    )
        .into_response();
    if let Some(id) = id {
        response.headers_mut().insert("x-user-id", id.into());
    }
    response
}

/// POST /api/v1/akunkeuangan → 200 AkunKeuanganPO (accountNumber di-generate dulu)
pub async fn akun_create(State(state): State<S>, Extension(user): Extension<AuthUser>, body: String) -> Response {
    let mut req: AkunKeuanganRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(r) => r,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/akunkeuangan"),
    };
    if let Some(denied) = deny_change(&state, &user, "AkunKeuangan", "/api/v1/akunkeuangan").await { return denied; }
    let email = user.0;
    req.actor_ident=actor_ident(&state,&email).await;
    match state.repo.create_akun_keuangan(req, &email).await {
        Ok(created) => (StatusCode::OK, Json(created)).into_response(),
        Err(e) => {
            if let Some(validation)=e.downcast_ref::<crate::db::ValidationError>() {
                return (StatusCode::BAD_REQUEST,Json(json!({"response":validation.0}))).into_response();
            }
            super::security::failure(e, "/api/v1/akunkeuangan")
        },
    }
}

/// PUT /api/v1/akunkeuangan → 200 AkunKeuanganPO (accountNumber di-resolve dari DB)
pub async fn akun_update(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    let mut req: AkunKeuanganRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(r) => r,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/akunkeuangan"),
    };
    if let Some(denied) = deny_change(&state, &actor, "AkunKeuangan", "/api/v1/akunkeuangan").await { return denied; }
    req.actor_ident=actor_ident(&state,&actor.0).await;
    match state.repo.update_akun_keuangan(req).await {
        Ok(updated) => (StatusCode::OK, Json(updated)).into_response(),
        Err(e) => super::security::failure(e, "/api/v1/akunkeuangan"),
    }
}

// ---------------------------------------------------------------------------
// CategoryController — base /api/v1/category (auth)
// ---------------------------------------------------------------------------

/// GET /api/v1/category/lists?idAkun= (required) → {"IdAkun": <long>, "data": [...]}
/// Kunci literal "IdAkun" (huruf I besar) — sesuai kode lama.
pub async fn category_lists(
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    let Some(id_akun_raw) = params.get("idAkun") else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/category/lists");
    };
    let Ok(id_akun) = id_akun_raw.parse::<i64>() else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/category/lists");
    };
    let query = match ListQuery::parse(List::Categories, &params) {
        Ok(query) => query,
        Err(message) => return errors::invalid_parameter("/api/v1/category/lists", &message),
    };
    let email = user.0;
    match state.repo.fetch_categories(id_akun, &email).await.and_then(|rows| listing(query, rows)) {
        Ok(list) => envelope(json!({ "data": list.rows, "IdAkun": id_akun }), list.extra),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/api/v1/category/lists")
        },
    }
}

/// GET /api/v1/category/detail?idAkun=&idC= (both required) → CategoryPO
pub async fn category_detail(
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    let (Some(id_akun_raw), Some(id_c_raw)) = (params.get("idAkun"), params.get("idC")) else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/category/detail");
    };
    let (Ok(id_akun), Ok(id_c)) = (id_akun_raw.parse::<i64>(), id_c_raw.parse::<i64>()) else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/category/detail");
    };
    let email = user.0;
    match state.repo.fetch_category_detail(id_akun, id_c, &email).await {
        Ok(Some(cat)) => (StatusCode::OK, Json(cat)).into_response(),
        Ok(None) => errors::whitelabel_error(StatusCode::NOT_FOUND, "/api/v1/category/detail"),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/api/v1/category/detail")
        },
    }
}

/// POST /api/v1/category → CategoryPO
pub async fn category_create(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    let cat: CategoryRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(c) => c,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/category"),
    };
    finance(&state, &actor, Change::Category(cat, true), "/api/v1/category").await
}

/// PUT /api/v1/category → CategoryPO
pub async fn category_update(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    let cat: CategoryRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(c) => c,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/category"),
    };
    finance(&state, &actor, Change::Category(cat, false), "/api/v1/category").await
}

// ---------------------------------------------------------------------------
// TransaksiKeuanganController — base /api/v1/transaksikeuangan (auth)
// ---------------------------------------------------------------------------

/// GET /api/v1/transaksikeuangan/lists?idAkun= → {"IdAkun": <long>, "data": [...]}
pub async fn tk_lists(
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    let Some(id_akun_raw) = params.get("idAkun") else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/transaksikeuangan/lists");
    };
    let Ok(id_akun) = id_akun_raw.parse::<i64>() else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/transaksikeuangan/lists");
    };
    let query = match ListQuery::parse(List::Transactions, &params) {
        Ok(query) => query,
        Err(message) => return errors::invalid_parameter("/api/v1/transaksikeuangan/lists", &message),
    };
    let email = user.0;
    let result = match &query {
        Some(query) => state.repo.query_transaksi_list_json(id_akun, &email, query).await,
        None => state.repo.fetch_transaksi_list_json(id_akun, &email).await,
    };
    match result {
        Ok(bytes) => (StatusCode::OK, [(axum::http::header::CONTENT_TYPE, "application/json")], bytes).into_response(),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/api/v1/transaksikeuangan/lists")
        },
    }
}

/// GET /api/v1/transaksikeuangan/report?idAkun= → {"IdAkun": <long>, "data": {...}}
/// Optional: date_from, date_to, jenis, category_id. See docs/LIST-QUERY.md.
pub async fn tk_report(
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    const PATH: &str = "/api/v1/transaksikeuangan/report";
    let Some(id_akun) = params.get("idAkun").and_then(|raw| raw.parse::<i64>().ok()) else {
        return errors::invalid_parameter(PATH, "idAkun must be an integer");
    };
    let query = match ListQuery::parse_report(&params) {
        Ok(query) => query,
        Err(message) => return errors::invalid_parameter(PATH, &message),
    };
    match state.repo.transaction_report(id_akun, &user.0, &query).await {
        Ok(report) => Json(json!({ "data": report, "IdAkun": id_akun })).into_response(),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, PATH)
        },
    }
}

/// GET /api/v1/transaksikeuangan/overview?idAkun= → {"IdAkun": <long>, "data": {...}}
/// Optional: date_from, date_to, jenis, category_id. See docs/LIST-QUERY.md.
pub async fn tk_overview(
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    const PATH: &str = "/api/v1/transaksikeuangan/overview";
    let Some(id_akun) = params.get("idAkun").and_then(|raw| raw.parse::<i64>().ok()) else {
        return errors::invalid_parameter(PATH, "idAkun must be an integer");
    };
    // The start is always three whole months back; other filters do not apply.
    let only_date_to = params.into_iter().filter(|(name, _)| name == "date_to").collect();
    let query = match ListQuery::parse_report(&only_date_to) {
        Ok(query) => query,
        Err(message) => return errors::invalid_parameter(PATH, &message),
    };
    match state.repo.transaction_overview(id_akun, &user.0, &query).await {
        Ok(overview) => Json(json!({ "data": overview, "IdAkun": id_akun })).into_response(),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, PATH)
        },
    }
}

/// GET /api/v1/budget?idAkun= → {"IdAkun": <long>, "data": [...]}
/// Optional: date, any day of the week and month to look at. See docs/LIST-QUERY.md.
pub async fn budget_lists(
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    const PATH: &str = "/api/v1/budget";
    let Some(id_akun) = params.get("idAkun").and_then(|raw| raw.parse::<i64>().ok()) else {
        return errors::invalid_parameter(PATH, "idAkun must be an integer");
    };
    let date = params.get("date").map(|day| ("date_to".to_string(), day.clone())).into_iter().collect();
    let query = match ListQuery::parse_report(&date) {
        Ok(query) => query,
        Err(message) => return errors::invalid_parameter(PATH, &message.replace("date_to", "date")),
    };
    match state.repo.budgets(id_akun, &user.0, &query).await {
        Ok(budgets) => Json(json!({ "data": budgets, "IdAkun": id_akun })).into_response(),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, PATH)
        },
    }
}

/// POST creates and PUT changes a budget; two budgets for the same category and period → 409.
pub async fn budget_write(State(state): State<S>, Extension(actor): Extension<AuthUser>, method: axum::http::Method, body: String) -> Response {
    const PATH: &str = "/api/v1/budget";
    match crate::util::jackson_serde::parse_request(&body) {
        Ok(budget) => finance(&state, &actor, Change::Budget(budget, method == axum::http::Method::POST), PATH).await,
        Err(_) => errors::whitelabel_error(StatusCode::BAD_REQUEST, PATH),
    }
}

/// POST /api/v1/transfer → {"id", "from", "to", "fee"}: the stored transactions
pub async fn transfer(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    const PATH: &str = "/api/v1/transfer";
    match crate::util::jackson_serde::parse_request(&body) {
        Ok(transfer) => finance(&state, &actor, Change::Transfer(transfer), PATH).await,
        Err(_) => errors::whitelabel_error(StatusCode::BAD_REQUEST, PATH),
    }
}

/// GET /api/v1/transaksikeuangan/detail?idAkun=&idTk= → {"IdAkun":..., "data": TransaksiPO}
pub async fn tk_detail(
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
    Extension(user): Extension<AuthUser>,
) -> Response {
    let (Some(id_akun_raw), Some(id_tk_raw)) = (params.get("idAkun"), params.get("idTk")) else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/transaksikeuangan/detail");
    };
    let (Ok(id_akun), Ok(id_tk)) = (id_akun_raw.parse::<i64>(), id_tk_raw.parse::<i64>()) else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/transaksikeuangan/detail");
    };
    let email = user.0;
    match state.repo.fetch_transaksi_detail(id_akun, id_tk, &email).await {
        Ok(Some(data)) => (StatusCode::OK, Json(serde_json::json!({ "data": data, "IdAkun": id_akun }))).into_response(),
        Ok(None) => errors::whitelabel_error(StatusCode::NOT_FOUND, "/api/v1/transaksikeuangan/detail"),
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/api/v1/transaksikeuangan/detail")
        },
    }
}

/// POST /api/v1/transaksikeuangan → TransaksiKeuanganPO (internalreference di-generate @PrePersist)
pub async fn tk_create(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    let tk: TransaksiKeuanganRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(t) => t,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/transaksikeuangan"),
    };
    finance(&state, &actor, Change::Transaction(tk, true), "/api/v1/transaksikeuangan").await
}

/// PUT /api/v1/transaksikeuangan → TransaksiKeuanganPO
pub async fn tk_update(State(state): State<S>, Extension(actor): Extension<AuthUser>, body: String) -> Response {
    let tk: TransaksiKeuanganRequest = match crate::util::jackson_serde::parse_request(&body) {
        Ok(t) => t,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/api/v1/transaksikeuangan"),
    };
    finance(&state, &actor, Change::Transaction(tk, false), "/api/v1/transaksikeuangan").await
}

// ---------------------------------------------------------------------------
// IntegrationController — base /api/v1/integration (permitAll, DENGAN SIDE EFFECT)
// ---------------------------------------------------------------------------

/// GET /api/v1/integration → 200 {"size": "N"}
/// SIDE EFFECT: tiap transaksi yang belum masuk settlement engine di-register
/// sebagai commit action (resend SI notification). Fase 1: resend logika DB-level
/// dijalankan; pengiriman JMS aktual adalah Fase 2.
pub async fn integration_check(State(state): State<S>, Extension(actor): Extension<AuthUser>) -> Response {
    if let Err(e) = state.repo.require_function(&actor.0, "UserAccount", 4).await {
        return super::security::failure(e, "/api/v1/integration");
    }
    match state.repo.fetch_transaksi_not_in_settlement_engine().await {
        Ok(list) => {
            let size = list.len();
            // Fase 2: register TKSIUpdateCommitAction per transaksi (kirim ke queue
            // siUpdateNotifications). Fase 1: hanya menghitung, dengan log.
            tracing::info!(
                "integration: {} transaksi belum masuk settlement engine (resend JMS = Fase 2)",
                size
            );
            (
                StatusCode::OK,
                Json(json!({ "size": size.to_string() })), // String.valueOf di Java → string
            )
                .into_response()
        }
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/api/v1/integration")
        },
    }
}

// ---------------------------------------------------------------------------
// AuditController — /event/* (administrator, Gson output)
// ---------------------------------------------------------------------------

/// The refusal for anyone but an administrator.
async fn audit_denied(state: &S, actor: &AuthUser, path: &str) -> Option<Response> {
    state.repo.require_function(&actor.0, "UserAccount", 4).await.err().map(|e| super::security::failure(e, path))
}
fn audit_bad_query(error: crate::audit::BadQuery, path: &str) -> Response {
    use crate::audit::BadQuery;
    match error {
        BadQuery::LimitTooLarge => (StatusCode::BAD_REQUEST, Json(json!({"response": BadQuery::LIMIT_MESSAGE}))).into_response(),
        BadQuery::Parameter(message) => errors::invalid_parameter(path, &message),
    }
}

/// GET /event/events — events, newest first. Every filter is optional here;
/// the Java service required all parameters to be present, possibly empty.
pub async fn audit_events(
    Extension(actor): Extension<AuthUser>,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
) -> Response {
    let path = "/event/events";
    if let Some(response) = audit_denied(&state, &actor, path).await { return response; }
    let query = match crate::audit::EventQuery::parse(&params) {
        Ok(query) => query,
        Err(error) => return audit_bad_query(error, path),
    };
    match state.repo.fetch_audit_events(&query).await {
        Ok(events) => Json(events).into_response(),
        Err(error) => super::security::failure(error, path),
    }
}
pub async fn event_entry_names(Extension(actor): Extension<AuthUser>, State(state): State<S>) -> Response {
    if let Some(response) = audit_denied(&state, &actor, "/event/evententrynames").await { return response; }
    Json(crate::audit::ENTRY_NAMES).into_response()
}
pub async fn event_types(Extension(actor): Extension<AuthUser>, State(state): State<S>) -> Response {
    if let Some(response) = audit_denied(&state, &actor, "/event/eventtypes").await { return response; }
    Json(crate::audit::EVENT_TYPES).into_response()
}

/// GET /event/evententries?eventId= (required) &limit= → JSON via Gson:
/// - dateFormat "yyyy-MM-dd'T'HH:mm:ssXXX" (offset, system zone)
/// - disableHtmlEscaping
/// - compressedData byte[] → Gson default (array angka)
pub async fn event_entries(
    Extension(actor): Extension<AuthUser>,
    Query(params): Query<HashMap<String, String>>,
    State(state): State<S>,
) -> Response {
    let Some(event_id) = params.get("eventId").filter(|v| !v.contains('\0')) else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, "/event/evententries");
    };
    if let Some(response) = audit_denied(&state, &actor, "/event/evententries").await { return response; }
    let limit = match crate::audit::parse_limit(&params) {
        Ok(limit) => limit,
        Err(error) => return audit_bad_query(error, "/event/evententries"),
    };
    match state.repo.fetch_event_entries(event_id).await {
        Ok(mut entries) => {
            entries.truncate(limit as usize);
            // Gson menulis List kosong sebagai [], List null sebagai null
            let json_str = serde_json::to_string(&entries).unwrap_or_else(|_| "null".to_string());
            (
                StatusCode::OK,
                [(axum::http::header::CONTENT_TYPE, "application/json")],
                json_str,
            )
                .into_response()
        }
        Err(error) => {
            errors::log_failure(&error);
            errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, "/event/evententries")
        },
    }
}

// ---------------------------------------------------------------------------
// Fallback & helpers
// ---------------------------------------------------------------------------

pub async fn fallback_404(req: axum::http::Request<axum::body::Body>) -> Response {
    let path = req.uri().path().to_string();
    errors::whitelabel_error(StatusCode::NOT_FOUND, &path)
}

/// 405 Method Not Allowed — Spring Boot tetap mengembalikan Whitelabel JSON.
/// Golden: golden/json/method_not_allowed.json (direkam dari sistem lama).
pub async fn fallback_405(req: axum::http::Request<axum::body::Body>) -> Response {
    let path = req.uri().path().to_string();
    errors::whitelabel_error(StatusCode::METHOD_NOT_ALLOWED, &path)
}

fn base_uri(headers: &HeaderMap) -> String {
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    format!("http://{}", host)
}

/// Without list parameters every row is returned unchanged, in repository order.
fn listing(query: Option<ListQuery>, rows: Vec<serde_json::Value>) -> anyhow::Result<Listing> {
    match query {
        Some(query) => query.apply(rows),
        None => Ok(Listing { rows, extra: Default::default() }),
    }
}

fn envelope(mut body: serde_json::Value, extra: serde_json::Map<String, serde_json::Value>) -> Response {
    body.as_object_mut().expect("JSON object").extend(extra);
    Json(body).into_response()
}

async fn actor_ident(state:&S,email:&str)->Option<i64> {
    state.repo.resolve_actor_ident(email).await.ok().flatten()
}


/// Changing financial data needs Initiate on the matching function, like the menus of
/// the web and mobile apps. Reading stays limited to the user's own data.
async fn deny_change(state: &S, actor: &AuthUser, function: &str, path: &str) -> Option<Response> {
    state.repo.require_function(&actor.0, function, 3).await.err().map(|e| super::security::failure(e, path))
}

async fn finance(state: &S, actor: &AuthUser, change: Change, path: &str) -> Response {
    let function = match change {
        Change::ArchiveAccount(_) => "AkunKeuangan",
        Change::Category(..) | Change::ArchiveCategory(_) => "Category",
        Change::Transaction(..) | Change::ArchiveTransaction(_) | Change::Transfer(_)
        | Change::Budget(..) | Change::ArchiveBudget(_) => "Transaction",
    };
    if let Some(denied) = deny_change(state, actor, function, path).await { return denied; }
    // `jenis` decides the direction. Transfers and budgets apply the same rule themselves.
    if matches!(&change, Change::Transaction(tk, _) if tk.nominal.as_ref().is_some_and(|v| !v.is_positive())) {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, path);
    }
    match state.repo.finance_change(&actor.0, change).await {
        Ok(value) => Json(value).into_response(),
        Err(e) => super::security::failure(e, path),
    }
}

pub async fn archive(
    State(state): State<S>, Extension(actor): Extension<AuthUser>,
    uri: axum::extract::OriginalUri, matched: axum::extract::MatchedPath,
    id: Result<Path<i64>, axum::extract::rejection::PathRejection>,
) -> Response {
    let Ok(Path(id)) = id else {
        return errors::whitelabel_error(StatusCode::BAD_REQUEST, uri.path());
    };
    let change = match matched.as_str() {
        "/api/v1/akunkeuangan/:id" => Change::ArchiveAccount(id),
        "/api/v1/category/:id" => Change::ArchiveCategory(id),
        "/api/v1/transaksikeuangan/:id" => Change::ArchiveTransaction(id),
        "/api/v1/budget/:id" => Change::ArchiveBudget(id),
        _ => return errors::whitelabel_error(StatusCode::NOT_FOUND, uri.path()),
    };
    finance(&state, &actor, change, uri.path()).await
}

/// Authenticated admin access check, retaining the legacy envelope.
pub async fn admin(State(state): State<S>, Extension(actor): Extension<AuthUser>) -> Response {
    if let Err(e) = state.repo.require_function(&actor.0, "UserAccount", 4).await {
        return super::security::failure(e, "/admin");
    }
    Json(json!({"timestamp":jiff::Timestamp::now().strftime("%Y-%m-%dT%H:%M:%S%.3f+00:00").to_string(),
        "status":200,"error":null,"path":"/admin"})).into_response()
}

pub async fn admin_options() -> Response {
    ([(axum::http::header::ALLOW, "GET,HEAD,OPTIONS")], ()).into_response()
}
