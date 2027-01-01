//! Request diagnostics without credentials, tokens, query strings or bodies.
use axum::{extract::Request, middleware::Next, response::Response};
use tracing::Instrument;

/// Database IDs only: they tie an event to a person without storing an email in logs.
pub fn record_id(field: &'static str, id: Option<i64>) {
    if let Some(id) = id { tracing::Span::current().record(field, id); }
}

/// Shared with the audit trail, so a log line and its audit event can be matched.
#[derive(Clone)]
pub struct RequestId(pub String);

pub async fn log_request(mut req: Request, next: Next) -> Response {
    let request_id = uuid::Uuid::new_v4().to_string();
    req.extensions_mut().insert(RequestId(request_id.clone()));
    let method = req.method().clone();
    // The route pattern, never the address itself: that can contain record IDs.
    let route = req.extensions().get::<axum::extract::MatchedPath>()
        .map_or_else(|| "unmatched".to_string(), |path| path.as_str().to_string());
    let span = tracing::info_span!("http", request_id = %request_id,
        method = %method, path = %route,
        actor_id = tracing::field::Empty, target_id = tracing::field::Empty);
    async move {
        let started = std::time::Instant::now();
        tracing::info!( "request started");
        let mut response = next.run(req).await;
        let status = response.status().as_u16();
        let elapsed = started.elapsed();
        crate::util::telemetry::record_request(&method, route, status, elapsed);
        let elapsed_ms = elapsed.as_millis() as u64;
        if status >= 500 {
            tracing::error!(status, elapsed_ms, "request completed");
        } else if status >= 400 {
            tracing::warn!(status, elapsed_ms, "request completed");
        } else {
            tracing::info!(status, elapsed_ms, "request completed");
        }
        response.headers_mut().insert("x-request-id", request_id.parse().unwrap());
        response
    }.instrument(span).await
}
