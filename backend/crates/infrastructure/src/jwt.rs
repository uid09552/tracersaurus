//! Token verification (design section 4): signature, issuer, audience, times
//! and lifetime, against the issuer's key set. Asymmetric algorithms only; the
//! algorithm is taken from the matching key, never from the token alone.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

pub use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header,
    errors::ErrorKind,
    jwk::{AlgorithmParameters, Jwk, KeyAlgorithm},
};
use serde_json::Value;
use tokio::sync::Mutex;
use tracersaurus_application::{
    auth::AuthError,
    ports::{Clock, TokenVerifier},
};

/// Clock difference tolerated for `exp` and `nbf`.
const LEEWAY: Duration = Duration::from_secs(60);
/// Unknown key ids cause at most one key set fetch per this long.
const REFRESH_INTERVAL: Duration = Duration::from_secs(60);
/// Cached keys are used for at most this long after the last good fetch.
const MAX_KEY_AGE: Duration = Duration::from_secs(3600);

fn rejected(reason: &'static str) -> AuthError {
    tracing::info!(reason, "JWT rejected");
    AuthError::Unauthorized
}

fn jwt_error(error: &jsonwebtoken::errors::Error) -> AuthError {
    let reason = match error.kind() {
        ErrorKind::InvalidAudience => "invalid_audience",
        ErrorKind::InvalidIssuer => "invalid_issuer",
        ErrorKind::InvalidSignature => "invalid_signature",
        ErrorKind::MissingRequiredClaim(_) => "missing_required_claim",
        ErrorKind::InvalidClaimFormat(_) => "invalid_claim_format",
        ErrorKind::InvalidAlgorithm | ErrorKind::UnsupportedAlgorithm => "invalid_algorithm",
        _ => "invalid_jwt",
    };
    rejected(reason)
}

/// What the verifier checks a token against.
#[derive(Debug, Clone)]
pub struct JwtSettings {
    pub issuer: String,
    pub audience: String,
    /// The longest `exp - iat` accepted.
    pub max_lifetime: Duration,
}

/// The key set could not be fetched. The cause is logged where it happens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyFetchError;

/// Where the issuer's keys come from.
pub trait KeySource: Send + Sync {
    fn fetch(&self) -> Pin<Box<dyn Future<Output = Result<JwkSet, KeyFetchError>> + Send + '_>>;
}

#[derive(Default)]
struct Cache {
    keys: Option<JwkSet>,
    /// When `keys` were fetched.
    fetched_at: Option<SystemTime>,
    /// When a fetch was last tried, successful or not.
    attempted_at: Option<SystemTime>,
}

pub struct JwtVerifier {
    settings: JwtSettings,
    source: Arc<dyn KeySource>,
    clock: Arc<dyn Clock>,
    cache: Mutex<Cache>,
}

fn since(now: SystemTime, then: Option<SystemTime>) -> Option<Duration> {
    then.map(|then| now.duration_since(then).unwrap_or_default())
}

/// The algorithms a key may be used with.
fn allowed(key: &Jwk) -> Vec<Algorithm> {
    if let Some(declared) = key.common.key_algorithm {
        return match declared {
            KeyAlgorithm::ES256 => vec![Algorithm::ES256],
            KeyAlgorithm::ES384 => vec![Algorithm::ES384],
            KeyAlgorithm::RS256 => vec![Algorithm::RS256],
            KeyAlgorithm::RS384 => vec![Algorithm::RS384],
            KeyAlgorithm::RS512 => vec![Algorithm::RS512],
            KeyAlgorithm::PS256 => vec![Algorithm::PS256],
            KeyAlgorithm::PS384 => vec![Algorithm::PS384],
            KeyAlgorithm::PS512 => vec![Algorithm::PS512],
            KeyAlgorithm::EdDSA => vec![Algorithm::EdDSA],
            // Shared-secret algorithms never verify here.
            _ => Vec::new(),
        };
    }
    match key.algorithm {
        AlgorithmParameters::EllipticCurve(_) => vec![Algorithm::ES256, Algorithm::ES384],
        AlgorithmParameters::RSA(_) => vec![
            Algorithm::RS256,
            Algorithm::RS384,
            Algorithm::RS512,
            Algorithm::PS256,
            Algorithm::PS384,
            Algorithm::PS512,
        ],
        AlgorithmParameters::OctetKeyPair(_) => vec![Algorithm::EdDSA],
        // Shared secrets and anything new never verify here.
        _ => Vec::new(),
    }
}

impl JwtVerifier {
    pub fn new(settings: JwtSettings, source: Arc<dyn KeySource>, clock: Arc<dyn Clock>) -> Self {
        Self {
            settings,
            source,
            clock,
            cache: Mutex::new(Cache::default()),
        }
    }

    /// The key with this id, fetching the key set when it is needed and
    /// allowed: never fetched yet, older than an hour, or an unknown id (at
    /// most once a minute).
    async fn key(&self, kid: &str) -> Result<Jwk, AuthError> {
        let now = self.clock.now();
        let mut cache = self.cache.lock().await;

        let age = since(now, cache.fetched_at);
        let expired = age.is_none_or(|age| age > MAX_KEY_AGE);
        let found = cache
            .keys
            .as_ref()
            .and_then(|set| set.find(kid))
            .cloned()
            .filter(|_| !expired);
        if let Some(key) = found {
            return Ok(key);
        }

        let may_fetch = since(now, cache.attempted_at).is_none_or(|ago| ago >= REFRESH_INTERVAL);
        if may_fetch {
            cache.attempted_at = Some(now);
            // A failed fetch keeps the cache as it is; the age check below decides.
            if let Ok(set) = self.source.fetch().await {
                cache.keys = Some(set);
                cache.fetched_at = Some(now);
            }
        }

        let fresh = since(now, cache.fetched_at).is_some_and(|age| age <= MAX_KEY_AGE);
        if !fresh {
            // No usable key set: not the caller's fault, and never access.
            return Err(AuthError::Unavailable);
        }
        cache
            .keys
            .as_ref()
            .and_then(|set| set.find(kid))
            .cloned()
            .ok_or_else(|| rejected("unknown_key_id"))
    }

    fn check(&self, token: &str, key: &Jwk, alg: Algorithm) -> Result<Value, AuthError> {
        let decoding = DecodingKey::from_jwk(key).map_err(|_| rejected("invalid_key"))?;
        let mut validation = Validation::new(alg);
        // Times are checked below against the injected clock, not the system's.
        validation.validate_exp = false;
        validation.validate_nbf = false;
        validation.set_audience(&[self.settings.audience.as_str()]);
        validation.set_issuer(&[self.settings.issuer.as_str()]);
        validation.set_required_spec_claims(&["exp", "aud", "iss"]);
        let claims = decode::<Value>(token, &decoding, &validation)
            .map_err(|error| jwt_error(&error))?
            .claims;

        // `exp` and `iat` are required, so the lifetime can be bounded.
        let seconds = |name: &str| claims.get(name).and_then(Value::as_u64);
        let (iat, exp) = seconds("iat")
            .zip(seconds("exp"))
            .ok_or_else(|| rejected("missing_or_invalid_token_time"))?;
        if exp.saturating_sub(iat) > self.settings.max_lifetime.as_secs() {
            return Err(rejected("token_lifetime_exceeded"));
        }
        let now = self
            .clock
            .now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(|_| AuthError::Unavailable)?
            .as_secs();
        let leeway = LEEWAY.as_secs();
        if exp.saturating_add(leeway) <= now {
            return Err(rejected("expired_token"));
        }
        if let Some(nbf) = claims.get("nbf") {
            // A present `nbf` that is not a number is not a valid token.
            let nbf = nbf.as_u64().ok_or_else(|| rejected("invalid_not_before"))?;
            if nbf > now.saturating_add(leeway) {
                return Err(rejected("token_not_yet_valid"));
            }
        }
        Ok(claims)
    }
}

impl TokenVerifier for JwtVerifier {
    fn verify<'a>(
        &'a self,
        token: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<Value, AuthError>> + Send + 'a>> {
        Box::pin(async move {
            let header = decode_header(token).map_err(|_| rejected("invalid_jwt_header"))?;
            let kid = header
                .kid
                .as_deref()
                .ok_or_else(|| rejected("missing_key_id"))?;
            let key = self.key(kid).await?;
            if !allowed(&key).contains(&header.alg) {
                return Err(rejected("invalid_algorithm"));
            }
            self.check(token, &key, header.alg)
        })
    }
}
