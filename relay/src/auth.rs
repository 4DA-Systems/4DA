//! JWT authentication for relay API.

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use jsonwebtoken::{decode, encode, DecodingKey, EncodingKey, Header, Validation};
use serde::{Deserialize, Serialize};

use crate::error::RelayError;

/// Read the JWT secret from the environment.
/// Returns an error instead of panicking so callers can produce proper HTTP responses.
/// An empty secret is refused: HS256 with an empty key would let anyone mint tokens.
fn jwt_secret() -> Result<String, RelayError> {
    let secret = std::env::var("JWT_SECRET")
        .map_err(|_| RelayError::Internal("JWT_SECRET environment variable not set".to_string()))?;
    if secret.is_empty() {
        return Err(RelayError::Internal(
            "JWT_SECRET environment variable is empty".to_string(),
        ));
    }
    Ok(secret)
}

// jsonwebtoken 12 builds HMAC keys fallibly (it refuses an empty key). `jwt_secret` already
// refuses one, so a failure here is a server fault, never a client's bad token: Internal, not Auth.
fn decoding_key(secret: &str) -> Result<DecodingKey, RelayError> {
    DecodingKey::from_secret(secret.as_bytes())
        .map_err(|e| RelayError::Internal(format!("JWT decoding key: {e}")))
}

fn encoding_key(secret: &str) -> Result<EncodingKey, RelayError> {
    EncodingKey::from_secret(secret.as_bytes())
        .map_err(|e| RelayError::Internal(format!("JWT encoding key: {e}")))
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct TeamClaims {
    pub team_id: String,
    pub client_id: String,
    pub role: String,
    pub exp: usize,
}

/// Extract authenticated team claims from the Authorization header.
pub struct AuthTeam(pub TeamClaims);

impl<S> FromRequestParts<S> for AuthTeam
where
    S: Send + Sync,
{
    type Rejection = RelayError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| RelayError::Auth("Missing Authorization header".to_string()))?;

        let token = header
            .strip_prefix("Bearer ")
            .ok_or_else(|| RelayError::Auth("Invalid Authorization format".to_string()))?;

        let jwt_secret = jwt_secret()?;

        let token_data =
            decode::<TeamClaims>(token, &decoding_key(&jwt_secret)?, &Validation::default())
                .map_err(|e| RelayError::Auth(format!("Invalid token: {e}")))?;

        Ok(AuthTeam(token_data.claims))
    }
}

/// Verify that the authenticated client is still a member of their claimed team
/// and that their role matches the current DB state.
/// Call this in any handler that needs fresh membership verification.
pub async fn verify_membership(
    pool: &sqlx::SqlitePool,
    claims: &TeamClaims,
) -> Result<TeamClaims, RelayError> {
    let row = sqlx::query_as::<_, (String,)>(
        "SELECT role FROM team_clients WHERE team_id = $1 AND client_id = $2",
    )
    .bind(&claims.team_id)
    .bind(&claims.client_id)
    .fetch_optional(pool)
    .await?;

    match row {
        Some((current_role,)) => Ok(TeamClaims {
            team_id: claims.team_id.clone(),
            client_id: claims.client_id.clone(),
            role: current_role,
            exp: claims.exp,
        }),
        None => Err(RelayError::Auth("Member no longer in team".to_string())),
    }
}

/// Issue a JWT for a team member.
pub fn issue_token(team_id: &str, client_id: &str, role: &str) -> Result<String, RelayError> {
    let jwt_secret = jwt_secret()?;

    let claims = TeamClaims {
        team_id: team_id.to_string(),
        client_id: client_id.to_string(),
        role: role.to_string(),
        exp: (chrono::Utc::now() + chrono::Duration::days(30)).timestamp() as usize,
    };

    let token = encode(&Header::default(), &claims, &encoding_key(&jwt_secret)?)?;

    Ok(token)
}

#[cfg(test)]
mod key_tests {
    use super::*;

    // jsonwebtoken 12 refuses an empty HMAC key; the relay reports that as its own fault (500),
    // never as the client's bad token (401).
    #[test]
    fn empty_hmac_key_is_an_internal_error() {
        assert!(matches!(decoding_key(""), Err(RelayError::Internal(_))));
        assert!(matches!(encoding_key(""), Err(RelayError::Internal(_))));
    }

    #[test]
    fn non_empty_hmac_key_builds() {
        assert!(decoding_key("test-only-secret").is_ok());
        assert!(encoding_key("test-only-secret").is_ok());
    }
}
