//! Shared budget across both login versions, bounded to 300 distinct keys.
use std::{collections::HashMap, sync::{LazyLock,Mutex}, time::{Duration, Instant}};
use sha2::{Digest, Sha256};

#[derive(Default)]
struct Window {
    buckets: HashMap<[u8;32], u8>,
    start: Option<Instant>,
    total: usize,
}
impl Window {
    fn allow(&mut self, email: &str, now: Instant) -> bool {
        if self.start.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60)) {
            self.buckets.clear();
            self.total = 0;
            self.start = Some(now);
        }
        if self.total >= 300 { return false; }
        let key: [u8;32] = Sha256::digest(email.trim().to_lowercase().as_bytes()).into();
        let count = self.buckets.entry(key).or_default();
        if *count >= 10 { return false; }
        *count += 1;
        self.total += 1;
        true
    }
}
pub fn allow(email: &str) -> bool {
    static WINDOW: LazyLock<Mutex<Window>> = LazyLock::new(Default::default);
    WINDOW.lock().is_ok_and(|mut window| window.allow(email, Instant::now()))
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
