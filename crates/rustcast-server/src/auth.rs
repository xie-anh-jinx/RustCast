//! Argon2 password hashing and JWT Bearer authentication for RustCast.

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::http::{header, HeaderMap, StatusCode};
use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use rustcast_core::{User, UserRole};
use serde::{Deserialize, Serialize};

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
}
