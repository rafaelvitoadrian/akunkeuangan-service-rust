//! Login budget shared by both login versions, per minute and in memory.
//!
//! A client is the visitor's address. Wrong passwords for one username slow down only
//! the client that sends them, so nobody can lock another person's account from
//! elsewhere. Wider limits still bound the Argon2 work and distributed guessing.
use axum::http::HeaderMap;
use std::{collections::HashMap, net::IpAddr, sync::{LazyLock,Mutex}, time::{Duration, Instant}};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

const TOTAL: usize = 600;
const PER_CLIENT: u8 = 30;
/// From all clients together; one client reaches about 8 before its delays stop it.
const PER_USERNAME: u8 = 100;
/// Used when the client is unknown, because everyone then looks the same.
const PER_USERNAME_UNKNOWN_CLIENT: u8 = 10;
/// Attempts without a delay; then 5, 10, 20, 40 and at most 60 seconds.
const FREE_ATTEMPTS: u32 = 5;
const MAX_DELAY_SECONDS: u64 = 60;
const FORGET_AFTER: Duration = Duration::from_secs(15 * 60);
const MIN_SECRET_CHARS: usize = 32;

struct Attempts { count: u32, last: Instant, blocked_until: Instant }

#[derive(Default)]
struct Limiter {
    start: Option<Instant>,
    total: usize,
    clients: HashMap<IpAddr, u8>,
    usernames: HashMap<[u8;32], u8>,
    unknown: HashMap<[u8;32], u8>,
    /// Kept across minutes. TOTAL bounds how many can be added before they expire.
    pairs: HashMap<([u8;32], IpAddr), Attempts>,
}
fn username_key(email: &str) -> [u8;32] { Sha256::digest(email.trim().to_lowercase().as_bytes()).into() }
fn used<K: std::hash::Hash + Eq>(map: &HashMap<K, u8>, key: &K) -> u8 { map.get(key).copied().unwrap_or(0) }

impl Limiter {
    fn allow(&mut self, client: Option<IpAddr>, email: &str, now: Instant) -> bool {
        if self.start.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60)) {
            self.clients.clear();
            self.usernames.clear();
            self.unknown.clear();
            self.pairs.retain(|_, v| now.duration_since(v.last) < FORGET_AFTER);
            self.total = 0;
            self.start = Some(now);
        }
        let user = username_key(email);
        if self.total >= TOTAL || used(&self.usernames, &user) >= PER_USERNAME { return false; }
        let Some(ip) = client else {
            if used(&self.unknown, &user) >= PER_USERNAME_UNKNOWN_CLIENT { return false; }
            *self.unknown.entry(user).or_default() += 1;
            return self.count(user);
        };
        if used(&self.clients, &ip) >= PER_CLIENT { return false; }
        let pair = self.pairs.entry((user, ip)).or_insert(Attempts { count: 0, last: now, blocked_until: now });
        if now < pair.blocked_until { return false; }
        // Counted before the password is checked, so parallel requests gain nothing.
        pair.count += 1;
        pair.last = now;
        if let Some(extra) = pair.count.checked_sub(FREE_ATTEMPTS) {
            pair.blocked_until = now + Duration::from_secs((5 << extra.min(4)).min(MAX_DELAY_SECONDS));
        }
        *self.clients.entry(ip).or_default() += 1;
        self.count(user)
    }
    fn count(&mut self, user: [u8;32]) -> bool {
        *self.usernames.entry(user).or_default() += 1;
        self.total += 1;
        true
    }
    fn succeeded(&mut self, client: Option<IpAddr>, email: &str) {
        if let Some(ip) = client { self.pairs.remove(&(username_key(email), ip)); }
    }
}
static LIMITER: LazyLock<Mutex<Limiter>> = LazyLock::new(Default::default);

pub fn allow(email: &str) -> bool { allow_from(None, email) }

pub fn allow_from(client: Option<IpAddr>, email: &str) -> bool {
    LIMITER.lock().is_ok_and(|mut limiter| limiter.allow(client, email, Instant::now()))
}

/// A correct password ends the delays of this client for this username.
pub fn succeeded(client: Option<IpAddr>, email: &str) {
    if let Ok(mut limiter) = LIMITER.lock() { limiter.succeeded(client, email); }
}

/// Who is logging in: the address from a trusted source, else the connection itself.
pub fn client(headers: &HeaderMap, peer: Option<IpAddr>) -> Option<IpAddr> {
    client_address(headers).or_else(|| peer.and_then(public_peer)).map(client_key)
}

/// The visitor's address from the website gateway or the reverse proxy. Set
/// LOGIN_CLIENT_IP_HEADER only when that proxy always overwrites the header; a
/// client could otherwise choose its own address.
pub fn client_address(headers: &HeaderMap) -> Option<IpAddr> {
    static SECRET: LazyLock<Option<String>> = LazyLock::new(|| {
        let secret = std::env::var("AKUN_GATEWAY_SECRET").ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())?;
        if secret.len() < MIN_SECRET_CHARS {
            tracing::warn!("AKUN_GATEWAY_SECRET is ignored: it needs at least {MIN_SECRET_CHARS} characters");
            return None;
        }
        Some(secret)
    });
    static HEADER: LazyLock<Option<String>> = LazyLock::new(|| {
        std::env::var("LOGIN_CLIENT_IP_HEADER").ok().filter(|v| !v.trim().is_empty())
    });
    gateway_ip(headers, SECRET.as_deref()).or_else(|| client_ip(headers, HEADER.as_deref()?))
}

/// Believed only together with the secret that the website gateway shares with us.
fn gateway_ip(headers: &HeaderMap, secret: Option<&str>) -> Option<IpAddr> {
    let sent = headers.get("x-akun-gateway-secret")?;
    // Equal-length digests: the comparison reveals neither content nor length.
    let matches: bool = Sha256::digest(sent.as_bytes()).ct_eq(&Sha256::digest(secret?.as_bytes())).into();
    if !matches { return None; }
    let ip: IpAddr = headers.get("x-akun-client-ip")?.to_str().ok()?.trim().parse().ok()?;
    Some(ip.to_canonical())
}

/// The nearest proxy appends the last address, so earlier ones are not trusted.
fn client_ip(headers: &HeaderMap, name: &str) -> Option<IpAddr> {
    let value = headers.get_all(name.trim()).iter().next_back()?.to_str().ok()?;
    let ip: IpAddr = value.rsplit(',').next()?.trim().parse().ok()?;
    Some(ip.to_canonical())
}

/// A private connection address is our own reverse proxy, which all users share.
fn public_peer(ip: IpAddr) -> Option<IpAddr> {
    let ip = ip.to_canonical();
    let private = match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local()
            || (v.octets()[0] == 100 && v.octets()[1] & 0xc0 == 64),
        IpAddr::V6(v) => v.is_loopback() || v.is_unique_local() || v.is_unicast_link_local(),
    };
    (!private).then_some(ip)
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

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "0123456789abcdef0123456789abcdef";
    fn ip(value: &str) -> Option<IpAddr> { Some(value.parse().unwrap()) }
    fn seconds(n: u64) -> Duration { Duration::from_secs(n) }

    #[test]
    fn one_client_cannot_use_up_the_global_window() {
        let (mut limiter, now) = (Limiter::default(), Instant::now());
        let attacker = ip("192.0.2.1");
        assert_eq!((0..1_000).filter(|i| limiter.allow(attacker, &i.to_string(), now)).count(), 30);
        assert!(limiter.allow(ip("192.0.2.2"), "user", now));
        assert!(limiter.allow(attacker, "user", now + seconds(60)));
    }

    #[test]
    fn another_client_cannot_lock_a_username() {
        let (mut limiter, start) = (Limiter::default(), Instant::now());
        let (attacker, owner) = (ip("192.0.2.1"), ip("192.0.2.2"));
        // Ten minutes of guessing, twice per second: 5 at once, then about one a minute.
        let accepted = (0..1_200).filter(|i| limiter.allow(attacker, "Victim", start + Duration::from_millis(i * 500))).count();
        assert!((10..=20).contains(&accepted), "{accepted}");
        let now = start + seconds(600);
        assert!(!limiter.allow(attacker, " victim ", now));
        assert!(limiter.allow(owner, "victim", now));
        assert!(limiter.allow(attacker, "someone else", now));
    }

    #[test]
    fn delays_grow_and_end_after_a_correct_password() {
        let (mut limiter, start) = (Limiter::default(), Instant::now());
        let client = ip("192.0.2.1");
        for _ in 0..5 { assert!(limiter.allow(client, "user", start)); }
        let mut now = start;
        for delay in [5, 10, 20, 40, 60, 60] {
            assert!(!limiter.allow(client, "user", now + seconds(delay - 1)), "{delay}");
            now += seconds(delay);
            assert!(limiter.allow(client, "user", now), "{delay}");
        }
        limiter.succeeded(client, "USER");
        for _ in 0..5 { assert!(limiter.allow(client, "user", now)); }
        assert!(!limiter.allow(client, "user", now));
        // Forgotten after a quiet period.
        for _ in 0..5 { assert!(limiter.allow(client, "user", now + FORGET_AFTER)); }
    }

    #[test]
    fn wide_limits_bound_distributed_attempts() {
        let (mut limiter, now) = (Limiter::default(), Instant::now());
        let from = |n: u32| Some(IpAddr::from(std::net::Ipv4Addr::from(0xC000_0200 + n)));
        assert_eq!((0..1_000).filter(|n| limiter.allow(from(*n), "user", now)).count(), 100);
        assert_eq!((0..1_000).filter(|n| limiter.allow(from(*n), &n.to_string(), now)).count(), 500);
        assert!(limiter.allow(from(0), "user", now + seconds(60)));
    }

    #[test]
    fn unknown_clients_share_a_small_budget_per_username() {
        let (mut limiter, now) = (Limiter::default(), Instant::now());
        for _ in 0..10 { assert!(limiter.allow(None, "User", now)); }
        assert!(!limiter.allow(None, " user ", now));
        assert!(limiter.allow(ip("192.0.2.1"), "user", now));
        assert!(limiter.allow(None, "user", now + seconds(60)));
    }

    #[test]
    fn gateway_address_needs_the_shared_secret() {
        let read = |address: Option<&str>, sent: Option<&str>, secret: Option<&str>| {
            let mut headers = HeaderMap::new();
            if let Some(v) = address { headers.insert("x-akun-client-ip", v.parse().unwrap()); }
            if let Some(v) = sent { headers.insert("x-akun-gateway-secret", v.parse().unwrap()); }
            gateway_ip(&headers, secret)
        };
        let address = Some("203.0.113.7");
        assert_eq!(read(address, Some(SECRET), Some(SECRET)), ip("203.0.113.7"));
        assert_eq!(read(Some("::ffff:203.0.113.7"), Some(SECRET), Some(SECRET)), ip("203.0.113.7"));
        for (address, sent, secret) in [
            (address, None, Some(SECRET)), (address, Some("wrong"), Some(SECRET)), (address, Some(""), Some(SECRET)),
            (address, Some(SECRET), None), (None, Some(SECRET), Some(SECRET)),
            (Some("unknown"), Some(SECRET), Some(SECRET)), (Some("203.0.113.7, 192.0.2.1"), Some(SECRET), Some(SECRET)),
        ] {
            assert_eq!(read(address, sent, secret), None, "{address:?} {sent:?}");
        }
    }

    #[test]
    fn a_connection_from_our_own_proxy_is_not_a_client() {
        for shared in ["127.0.0.1", "10.0.0.5", "172.18.0.1", "192.168.1.4", "100.64.0.3", "::1", "fd12::1", "::ffff:10.0.0.5"] {
            assert_eq!(client(&HeaderMap::new(), ip(shared)), None, "{shared}");
        }
        assert_eq!(client(&HeaderMap::new(), ip("203.0.113.7")), ip("203.0.113.7"));
        assert_eq!(client(&HeaderMap::new(), ip("2001:db8:1:2:3:4:5:6")), ip("2001:db8:1:2::"));
        assert_eq!(client(&HeaderMap::new(), None), None);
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
}
