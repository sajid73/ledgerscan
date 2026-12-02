use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Hash baked into the program at build time: set REGSCAN_PASSWORD_HASH when building.
/// Without it, the documented default password "change-me-now" is accepted (development only).
pub fn embedded_hash() -> &'static str {
    option_env!("REGSCAN_PASSWORD_HASH").unwrap_or(DEFAULT_PASSWORD_HASH)
}

/// Argon2id hash of "change-me-now".
pub const DEFAULT_PASSWORD_HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$yJx67SglB/DnRsAG0mIoJg$d5GaQteCOcbJgwK1sLulh1lNR3MnFlV1pOn/rIe7zLo";

pub fn hash_password(password: &str) -> String {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default().hash_password(password.as_bytes(), &salt).expect("hashing").to_string()
}

pub fn verify_against(password: &str, hash: &str) -> bool {
    match PasswordHash::new(hash) {
        Ok(h) => Argon2::default().verify_password(password.as_bytes(), &h).is_ok(),
        Err(_) => false,
    }
}

pub fn verify_password(password: &str) -> bool {
    verify_against(password, embedded_hash())
}

/// Keeps Settings unlocked for a while after a correct password.
pub struct UnlockSession {
    until: Mutex<Option<Instant>>,
    hash: String,
}

impl UnlockSession {
    pub fn new() -> UnlockSession {
        UnlockSession::with_hash(embedded_hash())
    }

    pub fn with_hash(hash: &str) -> UnlockSession {
        UnlockSession { until: Mutex::new(None), hash: hash.to_string() }
    }

    pub fn unlock(&self, password: &str, minutes: u32) -> bool {
        self.unlock_at(password, minutes, Instant::now())
    }

    pub fn unlock_at(&self, password: &str, minutes: u32, now: Instant) -> bool {
        if verify_against(password, &self.hash) {
            *self.until.lock().unwrap() = Some(now + Duration::from_secs(minutes as u64 * 60));
            true
        } else {
            false
        }
    }

    pub fn is_unlocked(&self) -> bool {
        self.is_unlocked_at(Instant::now())
    }

    pub fn is_unlocked_at(&self, now: Instant) -> bool {
        matches!(*self.until.lock().unwrap(), Some(t) if now < t)
    }

    pub fn lock(&self) {
        *self.until.lock().unwrap() = None;
    }
}

impl Default for UnlockSession {
    fn default() -> Self {
        Self::new()
    }
}
