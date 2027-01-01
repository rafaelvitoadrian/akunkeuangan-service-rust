//! Optional export of metrics and warnings to Grafana over OTLP/HTTP.
//!
//! Off unless `OTEL_EXPORTER_OTLP_ENDPOINT` is set. When it is on, requests only
//! update counters and a bounded queue in memory; two background threads send
//! them. If Grafana is slow, unreachable or refuses the data, that data is
//! dropped and the service continues as if nothing was configured.
//!
//! Exported: route patterns, methods, status codes, durations, connection counts
//! and this crate's log lines. Never emails, tokens, bodies, names or amounts.
use opentelemetry::{global, metrics::{Counter, Histogram}, KeyValue};
use opentelemetry_appender_tracing::layer::{OpenTelemetryTracingBridge, TracingSpanAttributes};
use opentelemetry_http::{Bytes, HttpClient, HttpError, Request, Response};
use opentelemetry_otlp::{LogExporter, MetricExporter, Protocol, WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::{logs::SdkLoggerProvider, metrics::SdkMeterProvider, Resource};
use std::{
    sync::{atomic::{AtomicBool, Ordering}, LazyLock, OnceLock},
    time::{Duration, Instant},
};
use tracing::{Level, Metadata};
use tracing_subscriber::{filter::filter_fn, registry::LookupSpan, Layer};

const SCOPE: &str = env!("CARGO_PKG_NAME");
/// Only a background thread ever waits this long.
const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Dropping a provider stops its background thread, so they live here.
static PROVIDERS: OnceLock<(SdkMeterProvider, SdkLoggerProvider)> = OnceLock::new();

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_string()).filter(|value| !value.is_empty())
}

/// Sends for one signal and logs only when that starts or stops working, so an
/// outage of Grafana does not fill the local log.
#[derive(Debug)]
struct Sender {
    signal: &'static str,
    client: reqwest::blocking::Client,
    failing: AtomicBool,
}

#[async_trait::async_trait]
impl HttpClient for Sender {
    async fn send_bytes(&self, request: Request<Bytes>) -> Result<Response<Bytes>, HttpError> {
        let result = self.client.send_bytes(request).await;
        // The error text can contain the address, so only its kind is logged.
        let problem = match &result {
            Ok(response) if response.status().is_success() => None,
            Ok(response) => Some(format!("HTTP {}", response.status().as_u16())),
            Err(_) => Some("no connection".to_string()),
        };
        let failing = problem.is_some();
        if self.failing.swap(failing, Ordering::Relaxed) != failing {
            match problem {
                Some(problem) => tracing::warn!(signal = self.signal, problem,
                    "Grafana does not accept data; the service is not affected"),
                None => tracing::info!(signal = self.signal, "Grafana accepts data again"),
            }
        }
        result
    }
}

fn sender(signal: &'static str) -> Result<Sender, String> {
    // Keeps a provider that is already installed.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::blocking::Client::builder()
        .timeout(SEND_TIMEOUT)
        // The credentials belong to the configured address only.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "the HTTPS client could not be created".to_string())?;
    Ok(Sender { signal, client, failing: AtomicBool::new(false) })
}

fn resource() -> Resource {
    let instance = setting("HOSTNAME").unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    Resource::builder()
        .with_service_name(setting("OTEL_SERVICE_NAME").unwrap_or_else(|| "akunkeuangan-service-rust".into()))
        .with_attributes([
            KeyValue::new("service.version", env!("CARGO_PKG_VERSION")),
            KeyValue::new("service.instance.id", instance),
        ])
        .build()
}

/// What Grafana receives of the log: this crate's lines without the one per
/// successful request, which the metrics already count.
fn exported(meta: &Metadata<'_>) -> bool {
    let target = meta.target();
    meta.is_span()
        || (target.starts_with(SCOPE)
            && target != module_path!()
            && !(target.ends_with("::request_log") && *meta.level() == Level::INFO))
}

/// Call once, before the async runtime starts. `None` when nothing is configured.
pub fn start<S>() -> Result<Option<impl Layer<S>>, String>
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
{
    let disabled = setting("OTEL_SDK_DISABLED").is_some_and(|value| value.eq_ignore_ascii_case("true"));
    if disabled || setting("OTEL_EXPORTER_OTLP_ENDPOINT").is_none() {
        return Ok(None);
    }
    let invalid = |_| "OTEL_EXPORTER_OTLP_ENDPOINT or OTEL_EXPORTER_OTLP_HEADERS is invalid".to_string();
    let metrics = MetricExporter::builder().with_http().with_protocol(Protocol::HttpBinary)
        .with_timeout(SEND_TIMEOUT).with_http_client(sender("metrics")?).build().map_err(invalid)?;
    let logs = LogExporter::builder().with_http().with_protocol(Protocol::HttpBinary)
        .with_timeout(SEND_TIMEOUT).with_http_client(sender("logs")?).build().map_err(invalid)?;
    let resource = resource();
    let meters = SdkMeterProvider::builder().with_periodic_exporter(metrics).with_resource(resource.clone()).build();
    let logger = SdkLoggerProvider::builder().with_batch_exporter(logs).with_resource(resource).build();
    let layer = OpenTelemetryTracingBridge::builder(&logger)
        .with_tracing_span_attributes(TracingSpanAttributes::allowlist(["request_id", "method", "path"]))
        .build()
        .with_filter(filter_fn(exported));

    global::set_meter_provider(meters.clone());
    let _ = PROVIDERS.set((meters, logger));
    let started = Instant::now();
    global::meter(SCOPE).f64_observable_gauge("process.uptime").with_unit("s")
        .with_callback(move |gauge| gauge.observe(started.elapsed().as_secs_f64(), &[]))
        .build();
    // Prometheus only sees an increase of a series it already knows. Without these
    // zeros the first failure after a start would not show up as one.
    for outcome in OUTCOMES { RESPONSES.add(0, &[KeyValue::new("outcome", outcome)]); }
    Ok(Some(layer))
}

const OUTCOMES: [&str; 3] = ["success", "client_error", "server_error"];

static RESPONSES: LazyLock<Counter<u64>> =
    LazyLock::new(|| global::meter(SCOPE).u64_counter("http.server.responses").build());

static REQUESTS: LazyLock<Histogram<f64>> = LazyLock::new(|| {
    global::meter(SCOPE).f64_histogram("http.server.request.duration").with_unit("s")
        .with_boundaries(vec![0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0])
        .build()
});

/// Costs nothing worth measuring while the export is off.
pub fn record_request(method: &axum::http::Method, route: String, status: u16, elapsed: Duration) {
    if PROVIDERS.get().is_none() { return; }
    // Clients can invent methods; each new value would be stored separately.
    let method = match method.as_str() {
        "GET" => "GET", "POST" => "POST", "PUT" => "PUT", "DELETE" => "DELETE",
        "PATCH" => "PATCH", "HEAD" => "HEAD", "OPTIONS" => "OPTIONS", _ => "_OTHER",
    };
    let outcome = OUTCOMES[match status { 500.. => 2, 400.. => 1, _ => 0 }];
    RESPONSES.add(1, &[KeyValue::new("outcome", outcome)]);
    REQUESTS.record(elapsed.as_secs_f64(), &[
        KeyValue::new("http.request.method", method),
        KeyValue::new("http.route", route),
        KeyValue::new("http.response.status_code", i64::from(status)),
    ]);
}

#[cfg(feature = "postgres")]
pub fn observe_pool(pool: &sqlx::PgPool) {
    if PROVIDERS.get().is_none() { return; }
    let meter = global::meter(SCOPE);
    let max = i64::from(pool.options().get_max_connections());
    let pool = pool.clone();
    meter.i64_observable_up_down_counter("db.client.connection.count").with_unit("{connection}")
        .with_callback(move |count| {
            let idle = pool.num_idle() as i64;
            for (state, value) in [("idle", idle), ("used", i64::from(pool.size()) - idle)] {
                count.observe(value.max(0), &[KeyValue::new("db.client.connection.state", state)]);
            }
        })
        .build();
    meter.i64_observable_up_down_counter("db.client.connection.max").with_unit("{connection}")
        .with_callback(move |count| count.observe(max, &[]))
        .build();
}
