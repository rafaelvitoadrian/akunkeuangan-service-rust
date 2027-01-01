//! Runs the real server against a fake Grafana: whatever state that is in,
//! the API must start and answer as if no export was configured.
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const EMAIL: &str = "private-person@example.test";
const PASSWORD: &str = "private-password-123";

struct Server { child: Child, port: u16, log: Arc<Mutex<String>> }

impl Drop for Server {
    fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); }
}

fn request(port: u16, method: &str, path: &str) -> std::io::Result<(u16, Duration)> {
    let started = Instant::now();
    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    write!(stream, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer)?;
    let status = answer.split(' ').nth(1).and_then(|code| code.parse().ok()).unwrap_or(0);
    Ok((status, started.elapsed()))
}

impl Server {
    fn start(env: &[(&str, &str)]) -> Self {
        let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut command = Command::new(env!("CARGO_BIN_EXE_akunkeuangan_service"));
        for (name, _) in std::env::vars().filter(|(name, _)| name.starts_with("OTEL_") || name.to_lowercase().ends_with("_proxy")) {
            command.env_remove(name);
        }
        let mut child = command
            // No .env of the developer.
            .current_dir(std::env::temp_dir())
            .envs([("REPO_BACKEND", "memory"), ("RUST_LOG", "info"), ("APP_LOG_FILE", ""),
                ("SEED_USER", &format!("{EMAIL}|{PASSWORD}")), ("PORT", &port.to_string()),
                ("OTEL_METRIC_EXPORT_INTERVAL", "200"), ("OTEL_BLRP_SCHEDULE_DELAY", "200")])
            .envs(env.iter().copied())
            .stdout(Stdio::piped())
            .spawn().unwrap();
        let log = Arc::new(Mutex::new(String::new()));
        let (mut output, copy) = (child.stdout.take().unwrap(), log.clone());
        std::thread::spawn(move || {
            let mut buffer = [0; 4096];
            while let Ok(read @ 1..) = output.read(&mut buffer) {
                copy.lock().unwrap().push_str(&String::from_utf8_lossy(&buffer[..read]));
            }
        });
        let server = Self { child, port, log };
        server.wait_for("the server to listen", |s| request(s.port, "GET", "/health/ready").is_ok());
        server
    }

    fn wait_for(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(15);
        while !done(self) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}:\n{}", self.log.lock().unwrap());
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn logged(&self, text: &str) -> usize { self.log.lock().unwrap().matches(text).count() }

    /// Same answers, promptly, for as long as the exporter keeps trying.
    fn works_normally(&self) {
        let check = |method: &str, path: &str, expected: u16| {
            let (status, elapsed) = request(self.port, method, path).unwrap();
            assert_eq!(status, expected, "{method} {}", path.split('?').next().unwrap());
            assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
        };
        // Once: login attempts are limited per minute.
        check("POST", &format!("/api/v1/user/login?email={EMAIL}&password={PASSWORD}"), 200);
        for _ in 0..25 {
            check("GET", "/health/ready", 200);
            check("GET", "/api/v1/akunkeuangan/12345", 403);
            std::thread::sleep(Duration::from_millis(40));
        }
    }
}

/// Answers every request with `status`, or never when it is `None`.
fn collector(status: Arc<Mutex<Option<u16>>>) -> (String, Arc<Mutex<Vec<(String, Vec<u8>)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}/otlp", listener.local_addr().unwrap());
    let received = Arc::new(Mutex::new(Vec::new()));
    let copy = received.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (mut stream, status, copy) = (stream.unwrap(), status.clone(), copy.clone());
            std::thread::spawn(move || {
                let (mut data, mut buffer) = (Vec::new(), [0; 8192]);
                loop {
                    let Some(end) = data.windows(4).position(|part| part == b"\r\n\r\n") else {
                        match stream.read(&mut buffer) { Ok(read @ 1..) => data.extend_from_slice(&buffer[..read]), _ => return }
                        continue;
                    };
                    let head = String::from_utf8_lossy(&data[..end]).into_owned();
                    let length: usize = head.lines()
                        .find_map(|line| line.to_lowercase().strip_prefix("content-length:").map(|n| n.trim().parse().unwrap()))
                        .unwrap_or(0);
                    while data.len() < end + 4 + length {
                        match stream.read(&mut buffer) { Ok(read @ 1..) => data.extend_from_slice(&buffer[..read]), _ => return }
                    }
                    copy.lock().unwrap().push((head, data[end + 4..end + 4 + length].to_vec()));
                    data.drain(..end + 4 + length);
                    let Some(status) = *status.lock().unwrap() else {
                        std::thread::sleep(Duration::from_secs(60));
                        return;
                    };
                    if write!(stream, "HTTP/1.1 {status} Test\r\nContent-Length: 0\r\n\r\n").is_err() { return; }
                }
            });
        }
    });
    (endpoint, received)
}

#[test]
fn nothing_is_sent_unless_an_endpoint_is_configured() {
    let (endpoint, received) = collector(Arc::new(Mutex::new(Some(200))));
    for env in [
        // Compose passes unset variables as empty text.
        vec![("OTEL_EXPORTER_OTLP_ENDPOINT", ""), ("OTEL_EXPORTER_OTLP_HEADERS", "")],
        vec![("OTEL_EXPORTER_OTLP_ENDPOINT", endpoint.as_str()), ("OTEL_SDK_DISABLED", "true")],
    ] {
        let server = Server::start(&env);
        server.works_normally();
        assert_eq!(server.logged("Grafana"), 0);
    }
    assert!(received.lock().unwrap().is_empty());
}

#[test]
fn an_unusable_address_is_reported_and_the_server_still_starts() {
    let server = Server::start(&[("OTEL_EXPORTER_OTLP_ENDPOINT", "not an address"),
        ("OTEL_EXPORTER_OTLP_HEADERS", "Authorization=Basic private-key")]);
    server.works_normally();
    assert_eq!(server.logged("Grafana export is off"), 1);
    assert_eq!(server.logged("private-key"), 0);
}

#[test]
fn an_unreachable_or_silent_grafana_does_not_slow_requests() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let (silent, received) = collector(Arc::new(Mutex::new(None)));
    for endpoint in [format!("http://{closed}"), silent] {
        let server = Server::start(&[("OTEL_EXPORTER_OTLP_ENDPOINT", &endpoint)]);
        server.works_normally();
    }
    assert!(!received.lock().unwrap().is_empty(), "the silent case was not exercised");
}

#[test]
fn data_arrives_without_private_content_and_outages_are_logged_once() {
    let status = Arc::new(Mutex::new(Some(401)));
    let (endpoint, received) = collector(status.clone());
    let server = Server::start(&[("OTEL_EXPORTER_OTLP_ENDPOINT", &endpoint),
        ("OTEL_EXPORTER_OTLP_HEADERS", "Authorization=Basic%20private-key")]);
    server.works_normally();
    // One line per signal, however often it was refused.
    server.wait_for("the refusal in the log", |s| s.logged("Grafana does not accept data") == 2);
    assert_eq!(server.logged("HTTP 401"), 2);

    *status.lock().unwrap() = Some(200);
    received.lock().unwrap().clear();
    request(server.port, "POST", &format!("/api/v1/user/login?email={EMAIL}&password=wrong")).unwrap();
    server.wait_for("the recovery in the log", |s| s.logged("Grafana accepts data again") == 2);
    server.works_normally();
    assert_eq!(server.logged("Grafana does not accept data"), 2);

    let received = received.lock().unwrap();
    let body = |path: &str| -> String {
        let all: Vec<u8> = received.iter().filter(|(head, _)| head.starts_with(&format!("POST /otlp/v1/{path} ")))
            .flat_map(|(_, body)| body.clone()).collect();
        String::from_utf8_lossy(&all).into_owned()
    };
    for (head, _) in received.iter() { assert!(head.contains("Basic private-key"), "credentials are decoded"); }
    let (metrics, logs) = (body("metrics"), body("logs"));
    for expected in ["http.server.request.duration", "/api/v1/user/login", "/api/v1/akunkeuangan/:id", "process.uptime", "http.server.responses", "server_error", "akunkeuangan-service-rust"] {
        assert!(metrics.contains(expected), "missing metric data: {expected}");
    }
    for expected in ["login rejected: invalid credentials", "request completed", "request_id", "/api/v1/user/login"] {
        assert!(logs.contains(expected), "missing log data: {expected}");
    }
    assert!(!logs.contains("request started"), "successful requests are counted, not logged");
    for private in [EMAIL, "private-person", PASSWORD, "private-key", "12345", "eyJ"] {
        assert!(!metrics.contains(private) && !logs.contains(private), "private data was sent");
    }
}
