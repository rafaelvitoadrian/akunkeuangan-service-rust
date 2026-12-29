//! Form/query binding used by Java's unannotated @ModelAttribute parameters.
use crate::{
    api::{auth_middleware::AuthUser, errors},
    security::*,
    AppState,
};
use axum::{
    extract::{Extension, OriginalUri, Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use std::sync::Arc;

pub fn failure(error: anyhow::Error, path: &str) -> Response {
    use crate::db::finance::Rejected;
    if let Some(reason) = error.downcast_ref::<Rejected>() {
        let status = match reason {
            Rejected::Invalid => StatusCode::BAD_REQUEST,
            Rejected::Missing => StatusCode::NOT_FOUND,
            Rejected::Conflict => StatusCode::CONFLICT,
        };
        return errors::whitelabel_error(status, path);
    }
    #[cfg(feature = "postgres")]
    if matches!(error.downcast_ref::<sqlx::Error>(), Some(sqlx::Error::RowNotFound)) {
        return errors::whitelabel_error(StatusCode::NOT_FOUND, path);
    }
    if let Some(denied) = error.downcast_ref::<AccessDenied>() {
        return (
            StatusCode::NOT_ACCEPTABLE,
            Json(serde_json::json!({"response":denied.to_string()})),
        )
            .into_response();
    }
    #[cfg(feature = "postgres")]
    if let Some(sqlx::Error::Database(db)) = error.downcast_ref::<sqlx::Error>() {
        if db.is_unique_violation() || db.is_foreign_key_violation() {
            return errors::whitelabel_error(StatusCode::CONFLICT, path);
        }
        // Class 22 is a data exception: the client sent a value the column cannot hold.
        if db.code().is_some_and(|code| code.starts_with("22")) {
            return errors::whitelabel_error(StatusCode::BAD_REQUEST, path);
        }
    }
    errors::log_failure(&error);
    errors::whitelabel_error(StatusCode::INTERNAL_SERVER_ERROR, path)
}
async fn read(state: Arc<AppState>, actor: AuthUser, query: SecurityQuery, path: &str) -> Response {
    if !matches!(query, SecurityQuery::AuthorizedProfiles) {
        if let Err(e) = state.repo.require_function(&actor.0, "UserAccount", 2).await {
            return failure(e, path);
        }
    }
    match state.repo.security_query(query, &actor.0).await {
        Ok(value) => Json(value).into_response(),
        Err(error) => failure(error, path),
    }
}
macro_rules! read_route {
    ($name:ident,$variant:expr) => {
        pub async fn $name(
            State(state): State<Arc<AppState>>,
            Extension(actor): Extension<AuthUser>,
            uri: OriginalUri,
        ) -> Response {
            read(state, actor, $variant, uri.0.path()).await
        }
    };
}
read_route!(roles, SecurityQuery::Roles(None));
read_route!(poa_roles, SecurityQuery::PoaRoles);
read_route!(functions, SecurityQuery::Functions);
read_route!(auth_levels, SecurityQuery::AuthLevels);
read_route!(access_levels, SecurityQuery::AccessLevels);
read_route!(authorized_profiles, SecurityQuery::AuthorizedProfiles);
pub async fn roles_search(
    State(state): State<Arc<AppState>>,
    Extension(actor): Extension<AuthUser>,
    Path(pattern): Path<String>,
    uri: OriginalUri,
) -> Response {
    read(
        state,
        actor,
        SecurityQuery::Roles(Some(pattern)),
        uri.0.path(),
    )
    .await
}
pub async fn write(
    State(state): State<Arc<AppState>>,
    Extension(actor): Extension<AuthUser>,
    uri: OriginalUri,
    method: axum::http::Method,
    headers: HeaderMap,
    body: String,
) -> Response {
    let is_form = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .eq_ignore_ascii_case("application/x-www-form-urlencoded")
        })
        .unwrap_or(false);
    let role = || bind_form::<RoleRequest>(uri.0.query(), &body, is_form);
    let profile = || bind_form::<ProfileRequest>(uri.0.query(), &body, is_form);
    let command = match uri.0.path().rsplit('/').next().unwrap_or("") {
        "create-user-role" => role().map(SecurityWrite::CreateRole),
        "update-user-role" if method == axum::http::Method::DELETE => role().map(SecurityWrite::DeleteRole),
        "update-user-role" => role().map(SecurityWrite::UpdateRole),
        "delete-user-role" => role().map(SecurityWrite::DeleteRole),
        "create-permission-profile" => profile().map(SecurityWrite::CreateProfile),
        "update-permission-profile" => profile().map(SecurityWrite::UpdateProfile),
        "deactivate-permission-profile" => profile().map(SecurityWrite::DeactivateProfile),
        _ => unreachable!(),
    };
    let command = match command {
        Ok(c) => c,
        Err(_) => return errors::whitelabel_error(StatusCode::BAD_REQUEST, uri.0.path()),
    };
    let target = match &command {
        SecurityWrite::CreateRole(_) | SecurityWrite::CreateProfile(_) => None,
        SecurityWrite::UpdateRole(r) | SecurityWrite::DeleteRole(r) => Some(r.ident_user_role),
        SecurityWrite::UpdateProfile(p) | SecurityWrite::DeactivateProfile(p) => Some(p.ident_permission_profile),
    };
    super::request_log::record_id("target_id", target);
    let created = target.is_none();
    match state.repo.security_write(command, &actor.0).await {
        Ok(serde_json::Value::Null) => errors::empty_body(StatusCode::OK),
        Ok(value) => {
            // Updates already recorded their target above.
            if created { super::request_log::record_id("target_id", value["ident"].as_i64()); }
            Json(value).into_response()
        }
        Err(error) => failure(error, uri.0.path()),
    }
}
