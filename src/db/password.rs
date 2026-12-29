//! Keep memory-intensive password work off Tokio workers and bound peak memory.
use anyhow::{anyhow, Result};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::{SaltString,rand_core::OsRng}};
use tokio::sync::Semaphore;

static SLOTS: Semaphore = Semaphore::const_new(2);

pub async fn encode(password: &str) -> Result<String> {
    let permit = SLOTS.acquire().await?;
    let input = password.to_owned();
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        Argon2::default().hash_password(input.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|hash| hash.to_string()).map_err(|_| anyhow!("password storage failed"))
    }).await?
}

/// Spend the same work when there is no usable hash, so response time does not
/// reveal which accounts exist.
pub async fn verify_absent(password: &str) -> Result<()> {
    static HASH: tokio::sync::OnceCell<String> = tokio::sync::OnceCell::const_new();
    let hash = HASH.get_or_try_init(|| encode("unused")).await?.clone();
    verify(password, hash).await.map(|_| ())
}

pub async fn verify(password: &str, encoded: String) -> Result<bool> {
    let permit = SLOTS.acquire().await?;
    let input = password.to_owned();
    Ok(tokio::task::spawn_blocking(move || {
        let _permit = permit;
        PasswordHash::new(&encoded).is_ok_and(|hash| {
            Argon2::default().verify_password(input.as_bytes(), &hash).is_ok()
        })
    }).await?)
}
