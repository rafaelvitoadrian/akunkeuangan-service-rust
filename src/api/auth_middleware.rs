//! Require a signed token and current session generation for protected routes.
//! Readiness is mounted separately by the router.

use crate::auth::validate_session;
use crate::AppState;
use axum::extract::{Request, State};
use axum::http::{header::AUTHORIZATION, StatusCode};
use axum::middleware::Next;
use axum::response::Response;
use std::sync::Arc;

/// Principal pengganti SecurityContextHolder.
#[derive(Clone, Debug)]
pub struct AuthUser(pub String);

/// New endpoints require authentication unless explicitly public.
pub fn is_permit_all(path: &str) -> bool {
    matches!(path, "/api/v1/user/login" | "/api/v1/user/loginv2")
}

pub async fn authenticate(
    State(state): State<Arc<AppState>>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path().to_string();

    let header = req
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok());

    let Some(header_value) = header else {
        if is_permit_all(&path) { return next.run(req).await; }
        return crate::api::errors::empty_body(StatusCode::FORBIDDEN);
    };

    let Some(token) = header_value.strip_prefix("Bearer ") else {
        if is_permit_all(&path) { return next.run(req).await; }
        return crate::api::errors::empty_body(StatusCode::FORBIDDEN);
    };

    match validate_session(token.trim(), &state.security_key) {
        Some((email,version)) => {
            match state.repo.session_version(&email).await {
                Ok(Some(current)) if current == version => (),
                Ok(_) => return crate::api::errors::empty_body(StatusCode::UNAUTHORIZED),
                Err(error) => {
                    crate::api::errors::log_failure(&error);
                    return crate::api::errors::empty_body(StatusCode::SERVICE_UNAVAILABLE);
                }
            }
            // Resolve the actor for changes (before they run) and for denied requests.
            let reads = req.method().is_safe();
            if !reads { record_actor(&state, &email).await; }
            req.extensions_mut().insert(AuthUser(email.clone()));
            let response = next.run(req).await;
            if reads && response.status() == StatusCode::NOT_ACCEPTABLE { record_actor(&state, &email).await; }
            response
        }
        None => crate::api::errors::empty_body(StatusCode::UNAUTHORIZED),
    }
}

async fn record_actor(state: &AppState, email: &str) {
    super::request_log::record_id("actor_id", state.repo.resolve_actor_ident(email).await.ok().flatten());
}

#[cfg(test)]
mod tests {
    use super::is_permit_all;

    #[test]
    fn only_login_routes_are_public() {
        assert!(is_permit_all("/api/v1/user/login"));
        assert!(is_permit_all("/api/v1/user/loginv2"));
        assert!(!is_permit_all("/api/v1/user/register"));
        // pola "/api/v1/integration/*" butuh satu segmen
        assert!(!is_permit_all("/api/v1/integration/run"));
        // direkam: tanpa segmen tetap butuh token
        assert!(!is_permit_all("/api/v1/integration"));
        // dua segmen tidak cocok dengan pola satu segmen
        assert!(!is_permit_all("/api/v1/user/login/extra"));
        assert!(!is_permit_all("/api/v2/user"));
        assert!(!is_permit_all("/api/v1/akunkeuangan"));
    }
}
