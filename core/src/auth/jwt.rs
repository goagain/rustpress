use chrono::{Duration, Utc};
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::env;
use std::sync::OnceLock;

const MIN_SECRET_LEN: usize = 32;

/// Secrets that have appeared in this repository's docs or source code.
const KNOWN_SECRETS: &[&str] = &["your-secret-key-change-in-production", "your-secret-key"];

static SECRET: OnceLock<String> = OnceLock::new();

fn random_secret() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

fn validate_secret(secret: &str) -> Result<(), String> {
    if KNOWN_SECRETS.contains(&secret) {
        return Err("JWT_SECRET is a publicly known example value".to_string());
    }
    if secret.len() < MIN_SECRET_LEN {
        return Err(format!(
            "JWT_SECRET must be at least {MIN_SECRET_LEN} characters"
        ));
    }
    Ok(())
}

/// JWT Claims
#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    pub sub: i64, // user id
    pub username: String,
    pub role: String,
    pub exp: i64, // expiration time
    pub iat: i64, // issued at
    pub token_type: String, // "access" or "refresh"
}

impl Claims {
    pub fn new(user_id: i64, username: String, role: String, token_type: String) -> Self {
        let now = Utc::now();
        let exp = match token_type.as_str() {
            "access" => now + Duration::hours(1), // Access token expires in 1 hour
            "refresh" => now + Duration::days(7),  // Refresh token expires in 7 days
            _ => now + Duration::hours(1),
        };

        Claims {
            sub: user_id,
            username,
            role,
            exp: exp.timestamp(),
            iat: now.timestamp(),
            token_type,
        }
    }
}

/// JWT utility
pub struct JwtUtil;

impl JwtUtil {
    /// Load and validate the signing secret. Call once at startup so that a
    /// weak secret stops the server instead of allowing forged tokens.
    pub fn init_secret() -> Result<(), String> {
        let secret = match env::var("JWT_SECRET") {
            Ok(secret) if !secret.is_empty() => {
                validate_secret(&secret)
                    .map_err(|e| format!("{e}. Generate one with: openssl rand -hex 32"))?;
                secret
            }
            _ => {
                tracing::warn!(
                    "JWT_SECRET is not set; using a random secret. Sessions will end on restart."
                );
                random_secret()
            }
        };
        let _ = SECRET.set(secret);
        Ok(())
    }

    fn get_secret() -> &'static str {
        SECRET.get_or_init(random_secret)
    }

    /// Generate Access Token
    pub fn generate_access_token(user_id: i64, username: String, role: String) -> Result<String, jsonwebtoken::errors::Error> {
        let claims = Claims::new(user_id, username, role, "access".to_string());
        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(Self::get_secret().as_bytes())?,
        )
    }

    /// Generate Refresh Token
    pub fn generate_refresh_token(user_id: i64, username: String, role: String) -> Result<String, jsonwebtoken::errors::Error> {
        let claims = Claims::new(user_id, username, role, "refresh".to_string());
        encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(Self::get_secret().as_bytes())?,
        )
    }

    /// Sign other data, which must contain the expiration time as `exp`
    pub fn sign<T: Serialize>(data: &T) -> Result<String, jsonwebtoken::errors::Error> {
        encode(
            &Header::default(),
            data,
            &EncodingKey::from_secret(Self::get_secret().as_bytes())?,
        )
    }

    /// Read data that was signed by this server and has not expired. The fields
    /// of each type must differ, so that one cannot be used as another.
    pub fn verify<T: DeserializeOwned>(text: &str) -> Result<T, jsonwebtoken::errors::Error> {
        let data = decode::<T>(
            text,
            &DecodingKey::from_secret(Self::get_secret().as_bytes())?,
            &Validation::default(),
        )?;
        Ok(data.claims)
    }

    /// Verify and parse Token
    pub fn verify_token(token: &str) -> Result<Claims, jsonwebtoken::errors::Error> {
        Self::verify(token)
    }

    /// Verify Refresh Token
    pub fn verify_refresh_token(token: &str) -> Result<Claims, jsonwebtoken::errors::Error> {
        let claims = Self::verify_token(token)?;
        if claims.token_type != "refresh" {
            return Err(jsonwebtoken::errors::Error::from(jsonwebtoken::errors::ErrorKind::InvalidToken));
        }
        Ok(claims)
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_known_and_short_secrets() {
        assert!(validate_secret("your-secret-key-change-in-production").is_err());
        assert!(validate_secret("short").is_err());
        assert!(validate_secret(&random_secret()).is_ok());
    }

    #[test]
    fn rejects_token_signed_with_old_default_secret() {
        let claims = Claims::new(1, "root".into(), "Root".into(), "access".into());
        let forged = encode(
            &Header::default(),
            &claims,
            &EncodingKey::from_secret(b"your-secret-key-change-in-production").unwrap(),
        )
        .unwrap();
        assert!(JwtUtil::verify_token(&forged).is_err());

        let valid = JwtUtil::generate_access_token(1, "root".into(), "Root".into()).unwrap();
        assert!(JwtUtil::verify_token(&valid).is_ok());
    }
}
