//! Admin password hashing (argon2id, PHC string format).
use argon2::password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;

pub fn is_hash(s: &str) -> bool {
    s.starts_with("$argon2")
}

pub fn hash(plain: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(plain.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hash password: {e}"))
}

/// Verify against a stored value. A non-hash stored value is a legacy plaintext password that
/// has not been migrated yet (e.g. read-only config); it is compared in constant time.
pub fn verify(plain: &str, stored: &str) -> bool {
    if stored.is_empty() {
        return false;
    }
    if is_hash(stored) {
        return PasswordHash::new(stored)
            .map(|h| Argon2::default().verify_password(plain.as_bytes(), &h).is_ok())
            .unwrap_or(false);
    }
    constant_time_eq(plain.as_bytes(), stored.as_bytes())
}

pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Random URL-safe secret (hex), `bytes` of entropy from the OS RNG.
pub fn random_token(bytes: usize) -> String {
    use argon2::password_hash::rand_core::RngCore;
    let mut buf = vec![0u8; bytes];
    OsRng.fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// Human-typable random password.
pub fn random_password() -> String {
    use argon2::password_hash::rand_core::RngCore;
    const CHARS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut buf = [0u8; 18];
    OsRng.fill_bytes(&mut buf);
    buf.iter().map(|b| CHARS[*b as usize % CHARS.len()] as char).collect()
}

/// Short fingerprint of the stored hash; sessions are bound to it so a password change
/// (from the UI, the CLI or a manual edit + reload) invalidates every existing session.
pub fn fingerprint(stored: &str) -> String {
    format!("{:x}", md5::compute(stored.as_bytes()))[..16].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roundtrip() {
        let h = hash("s3cret").unwrap();
        assert!(is_hash(&h));
        assert!(verify("s3cret", &h));
        assert!(!verify("wrong", &h));
        assert!(verify("legacy", "legacy"));
        assert!(!verify("x", ""));
    }
}
