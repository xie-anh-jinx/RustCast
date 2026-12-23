//! Argon2 password hashing and JWT Bearer authentication for RustCast.

use argon2::password_hash::rand_core::{OsRng, RngCore};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::http::{header, HeaderMap, StatusCode};
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rustcast_core::{User, UserRole};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// JWT claims embedded in Bearer tokens.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Claims {
    pub sub: u64,
    pub username: String,
    pub role: UserRole,
    pub exp: usize,
    pub iat: usize,
}

/// Hashes a plaintext password using Argon2id.
pub fn hash_password(password: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("failed to hash password: {e}"))
}

/// Verifies a plaintext password against a stored Argon2 PHC hash.
pub fn verify_password(password: &str, hash: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(hash) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

/// Issues a signed HS256 JWT valid for `ttl_hours` hours.
pub fn issue_jwt(user: &User, secret: &str, ttl_hours: i64) -> Result<String, String> {
    let now = Utc::now();
    let exp = (now + Duration::hours(ttl_hours)).timestamp() as usize;
    let claims = Claims {
        sub: user.id,
        username: user.username.clone(),
        role: user.role,
        exp,
        iat: now.timestamp() as usize,
    };

    encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| format!("failed to sign JWT: {e}"))
}

/// Verifies a JWT string and returns its decoded [`Claims`].
pub fn verify_jwt(token: &str, secret: &str) -> Result<Claims, StatusCode> {
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &Validation::default(),
    )
    .map(|data| data.claims)
    .map_err(|_| StatusCode::UNAUTHORIZED)
}

/// Extracts and verifies a `Bearer <token>` header from an HTTP request.
pub fn extract_bearer_claims(headers: &HeaderMap, secret: &str) -> Result<Claims, StatusCode> {
    let raw = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let token = raw.strip_prefix("Bearer ").ok_or(StatusCode::UNAUTHORIZED)?;
    verify_jwt(token.trim(), secret)
}

/// Generates a new AzuraCast-style API key (`rc_<hex>`), returning `(raw_key, prefix, sha256_hash)`.
pub fn generate_api_key() -> (String, String, String) {
    let mut random = [0u8; 24];
    OsRng.fill_bytes(&mut random);
    let raw = format!("rc_{}", hex::encode(random));
    let prefix = raw.chars().take(11).collect::<String>();
    let hash = hash_api_key(&raw);
    (raw, prefix, hash)
}

/// Computes the SHA-256 hex digest of an API key for fast O(1) PostgreSQL lookup.
pub fn hash_api_key(raw_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(raw_key.trim().as_bytes());
    hex::encode(hasher.finalize())
}

/// Extracts an `X-API-Key` header if present.
pub fn extract_api_key(headers: &HeaderMap) -> Option<String> {
    headers
        .get("x-api-key")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_and_verifies_passwords() {
        let hash = hash_password("super-secret-radio").unwrap();
        assert!(verify_password("super-secret-radio", &hash));
        assert!(!verify_password("wrong-password", &hash));
    }

    #[test]
    fn issues_and_verifies_jwt() {
        let user = User {
            id: 42,
            username: "admin".into(),
            email: "admin@rustcast.local".into(),
            role: UserRole::Admin,
            created_at: Utc::now(),
        };
        let token = issue_jwt(&user, "test-jwt-secret", 24).unwrap();
        let claims = verify_jwt(&token, "test-jwt-secret").unwrap();
        assert_eq!(claims.sub, 42);
        assert_eq!(claims.username, "admin");
        assert_eq!(claims.role, UserRole::Admin);
        assert!(verify_jwt(&token, "wrong-secret").is_err());
    }

    #[test]
    fn generates_and_hashes_api_keys() {
        let (raw, prefix, hash) = generate_api_key();
        assert!(raw.starts_with("rc_"));
        assert!(raw.starts_with(&prefix));
        assert_eq!(hash, hash_api_key(&raw));
        assert_ne!(hash, hash_api_key("rc_different"));
    }
}
