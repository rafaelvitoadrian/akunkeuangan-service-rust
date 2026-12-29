//! Shared budget across both login versions, bounded to 300 distinct keys.
//! LOGIN_CLIENT_IP_HEADER adds a per-client budget, so one anonymous client
//! cannot use up the global budget and lock every user out.
use axum::http::HeaderMap;
use std::{collections::HashMap, net::IpAddr, sync::{LazyLock,Mutex}, time::{Duration, Instant}};
use sha2::{Digest, Sha256};

#[derive(Default)]
struct Window {
    buckets: HashMap<[u8;32], u8>,
    clients: HashMap<IpAddr, u8>,
    start: Option<Instant>,
    total: usize,
}
impl Window {
    fn allow(&mut self, email: &str, now: Instant) -> bool { self.allow_from(None, email, now) }
    fn allow_from(&mut self, client: Option<IpAddr>, email: &str, now: Instant) -> bool {
        if self.start.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60)) {
            self.buckets.clear();
            self.clients.clear();
            self.total = 0;
            self.start = Some(now);
        }
        if self.total >= 300 { return false; }
        if client.is_some_and(|ip| self.clients.get(&ip).is_some_and(|n| *n >= 30)) { return false; }
        let key: [u8;32] = Sha256::digest(email.trim().to_lowercase().as_bytes()).into();
        let count = self.buckets.entry(key).or_default();
        if *count >= 10 { return false; }
        *count += 1;
        if let Some(ip) = client { *self.clients.entry(ip).or_default() += 1; }
        self.total += 1;
        true
    }
}
static WINDOW: LazyLock<Mutex<Window>> = LazyLock::new(Default::default);

pub fn allow(email: &str) -> bool {
    WINDOW.lock().is_ok_and(|mut window| window.allow(email, Instant::now()))
}

/// Set the header only when a trusted proxy always overwrites it; a client could
/// otherwise choose its own address. Unset keeps the global and email limits only.
pub fn allow_from(headers: &HeaderMap, email: &str) -> bool {
    let Some(client) = proxy_address(headers).map(client_key) else {
        return allow(email);
    };
    WINDOW.lock().is_ok_and(|mut window| window.allow_from(Some(client), email, Instant::now()))
}

/// The client address reported by the trusted proxy, if one is configured.
pub fn proxy_address(headers: &HeaderMap) -> Option<IpAddr> {
    static HEADER: LazyLock<Option<String>> = LazyLock::new(|| {
        std::env::var("LOGIN_CLIENT_IP_HEADER").ok().filter(|v| !v.trim().is_empty())
    });
    client_ip(headers, HEADER.as_deref()?)
}

/// The nearest proxy appends the last address, so earlier ones are not trusted.
fn client_ip(headers: &HeaderMap, name: &str) -> Option<IpAddr> {
    let value = headers.get_all(name.trim()).iter().next_back()?.to_str().ok()?;
    let ip: IpAddr = value.rsplit(',').next()?.trim().parse().ok()?;
    Some(ip.to_canonical())
}

fn client_key(ip: IpAddr) -> IpAddr {
    match ip {
        // One IPv6 customer usually controls a whole /64.
        IpAddr::V6(ip) => {
            IpAddr::V6((u128::from(ip) >> 64 << 64).into())
        }
        ip => ip,
    }
}

#[test]
fn one_client_cannot_use_up_the_global_window() {
    let mut window = Window::default();
    let now = Instant::now();
    let attacker = Some("192.0.2.1".parse().unwrap());
    let accepted = (0..1_000).filter(|i| window.allow_from(attacker, &i.to_string(), now)).count();
    assert_eq!(accepted, 30);
    assert!(window.allow_from(Some("192.0.2.2".parse().unwrap()), "user", now));
    assert!(window.allow_from(attacker, "user", now + Duration::from_secs(60)));
}

#[test]
fn client_address_comes_from_the_nearest_proxy() {
    let ip = |values: &[&str]| {
        let mut headers = HeaderMap::new();
        for value in values { headers.append("x-forwarded-for", value.parse().unwrap()); }
        client_ip(&headers, "X-Forwarded-For").map(client_key).map(|ip| ip.to_string())
    };
    assert_eq!(ip(&["198.51.100.9, 192.0.2.1"]).as_deref(), Some("192.0.2.1"));
    assert_eq!(ip(&["198.51.100.9", "192.0.2.1"]).as_deref(), Some("192.0.2.1"));
    assert_eq!(ip(&["2001:db8:1:2:3:4:5:6"]).as_deref(), Some("2001:db8:1:2::"));
    assert_eq!(ip(&["::ffff:192.0.2.1"]).as_deref(), Some("192.0.2.1"));
    assert_eq!(ip(&["unknown"]), None);
    assert_eq!(ip(&[]), None);
}

#[test]
fn bounded_login_window() {
    let mut window = Window::default();
    let now = Instant::now();
    for _ in 0..10 { assert!(window.allow("User", now)); }
    assert!(!window.allow(" user ", now));
    for i in 0..290 { assert!(window.allow(&i.to_string(), now)); }
    assert!(!window.allow("another", now));
    assert!(window.allow("user", now + Duration::from_secs(60)));
}
