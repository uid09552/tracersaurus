//! Personal API keys (task T4.3, ADR 0007, design section 5, REQ-KEY-001 to 007).
//!
//! A key belongs to a person and never gives more than its owner has: the
//! effective role is the lower of the key's role and the owner's role as last
//! seen on a login. Keys are managed only from a logged-in session (a JWT or
//! dev mode); a key calling these operations is refused. The secret is shown
//! once; the store keeps only a hash.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tracersaurus_domain::{
    DEV_TENANT_NAME, FieldProblem, Role, TenantId, TenantName, check_name, format_api_key,
    parse_api_key, parse_rfc3339, truncate_to_micros,
};

use crate::{
    auth::{AuthContext, AuthError, AuthMethod},
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::{Actor, is_id},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A key lives at most this long.
pub const KEY_LIFETIME_MAX_DAYS: i64 = 365;
/// Active (not revoked, not expired) keys per person.
pub const KEYS_PER_USER_MAX: u32 = 20;
/// An owner not seen on a login for longer than this makes the key fail.
pub const KEY_OWNER_MAX_STALENESS: Duration = Duration::from_secs(30 * 24 * 3600);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiKeyItem {
    /// The public ID (12 characters).
    pub id: String,
    pub name: String,
    pub role: Role,
    /// `trsk_<id>`.
    pub prefix: String,
    pub created_at: SystemTime,
    pub created_by: Actor,
    pub expires_at: SystemTime,
    pub last_used_at: Option<SystemTime>,
    pub revoked_at: Option<SystemTime>,
}

impl ApiKeyItem {
    /// The value the list is ordered by: microseconds since the epoch.
    pub fn sort_key(&self) -> String {
        tracersaurus_domain::unix_micros(self.created_at).to_string()
    }
}

/// What a caller sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewApiKey {
    pub name: String,
    pub role: Option<Role>,
    /// RFC 3339.
    pub expires_at: String,
}

/// The new key and the full text of it, which is never available again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedKey {
    pub item: ApiKeyItem,
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiKeyError {
    /// A rule is broken (422).
    Invalid(Vec<FieldProblem>),
    /// A key may not manage keys, or ask for a role above its owner's (403).
    Forbidden,
    /// Not the caller's own key, or unknown (404).
    NotFound,
    /// The cursor is not one the list made (400).
    BadCursor,
    /// The store cannot answer (503).
    Unavailable,
}

/// Makes the random parts of a key. The real one reads the operating system's
/// secure random source; tests use a counter.
pub trait KeyGenerator: Send + Sync {
    /// A new public ID (12 characters) and secret (52 characters).
    fn generate(&self) -> Result<(String, String), ApiKeyError>;
}

/// What the store needs to create a key. It hashes `secret` itself; the plain
/// secret is never stored.
#[derive(Debug, Clone)]
pub struct KeyRecord {
    pub id: String,
    pub secret: String,
    pub user_id: String,
    pub name: String,
    pub role: Role,
    pub expires_at: SystemTime,
    pub at: SystemTime,
    pub created_by: Actor,
    pub max_active: u32,
}

/// The owner and the key, as the authentication needs them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyOwner {
    pub tenant_id: TenantId,
    pub tenant: TenantName,
    pub user_id: String,
    pub subject: String,
    pub display_name: String,
    pub key_id: String,
    pub key_role: Role,
    /// The role on the owner's record, from their last login.
    pub owner_role: Role,
    pub owner_seen_at: SystemTime,
}

pub trait ApiKeyRepository: Send + Sync {
    /// `Invalid` when the owner has `max_active` active keys already.
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: KeyRecord,
    ) -> Fut<'a, Result<ApiKeyItem, ApiKeyError>>;

    /// The owner's keys, newest first, at most `limit + 1` after `after`
    /// (creation micros and ID).
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        user_id: &'a str,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<ApiKeyItem>, ApiKeyError>>;

    /// `NotFound` unless the key is the owner's. Revoking twice keeps the first time.
    fn revoke<'a>(
        &'a self,
        tenant: &'a TenantId,
        user_id: &'a str,
        id: &'a str,
        at: SystemTime,
    ) -> Fut<'a, Result<(), ApiKeyError>>;

    /// The owner of the key, if `secret` is right and the key is neither
    /// revoked nor expired at `now`; `None` for every other case, so a caller
    /// cannot tell them apart. Records the use (at most once a minute).
    fn authenticate<'a>(
        &'a self,
        id: &'a str,
        secret: &'a str,
        now: SystemTime,
    ) -> Fut<'a, Result<Option<KeyOwner>, ApiKeyError>>;
}

fn problem(pointer: &str, message: &str) -> FieldProblem {
    FieldProblem {
        pointer: pointer.to_owned(),
        message: message.to_owned(),
    }
}

pub struct ApiKeys {
    repository: Arc<dyn ApiKeyRepository>,
    generator: Arc<dyn KeyGenerator>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

impl ApiKeys {
    pub fn new(
        repository: Arc<dyn ApiKeyRepository>,
        generator: Arc<dyn KeyGenerator>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            repository,
            generator,
            clock,
            audit,
        }
    }

    /// A key cannot create, list or revoke keys (REQ-KEY-006).
    fn session_only(context: &AuthContext) -> Result<(), ApiKeyError> {
        if context.method == AuthMethod::ApiKey {
            return Err(ApiKeyError::Forbidden);
        }
        Ok(())
    }

    fn audited(&self, context: &AuthContext, id: &str) {
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            // Only the public part: `trsk_<id>`.
            resource: Some("api-key".to_owned()),
            resource_id: Some(id.to_owned()),
        });
    }

    pub async fn create(
        &self,
        context: &AuthContext,
        input: NewApiKey,
    ) -> Result<CreatedKey, ApiKeyError> {
        Self::session_only(context)?;
        let role = input.role.unwrap_or(context.role);
        if role > context.role {
            return Err(ApiKeyError::Forbidden);
        }
        let now = truncate_to_micros(self.clock.now());
        let mut problems = Vec::new();
        problems.extend(check_name("/name", &input.name));
        let expires_at = match parse_rfc3339(&input.expires_at) {
            None => {
                problems.push(problem("/expiresAt", tracersaurus_domain::NOT_A_TIME));
                None
            }
            Some(at) if at <= now => {
                problems.push(problem("/expiresAt", "must be in the future"));
                None
            }
            Some(at) if too_far(now, at) => {
                problems.push(problem("/expiresAt", "must be at most 365 days ahead"));
                None
            }
            Some(at) => Some(truncate_to_micros(at)),
        };
        let Some(expires_at) = expires_at.filter(|_| problems.is_empty()) else {
            return Err(ApiKeyError::Invalid(problems));
        };
        let (id, secret) = self.generator.generate()?;
        let item = self
            .repository
            .create(
                &context.tenant_id,
                KeyRecord {
                    id: id.clone(),
                    secret: secret.clone(),
                    user_id: context.user_id.clone(),
                    name: input.name,
                    role,
                    expires_at,
                    at: now,
                    created_by: Actor::of(context),
                    max_active: KEYS_PER_USER_MAX,
                },
            )
            .await?;
        self.audited(context, &id);
        Ok(CreatedKey {
            item,
            key: format_api_key(&id, &secret),
        })
    }

    pub async fn list(
        &self,
        context: &AuthContext,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Result<Vec<ApiKeyItem>, ApiKeyError> {
        Self::session_only(context)?;
        self.repository
            .list(&context.tenant_id, &context.user_id, after, limit)
            .await
    }

    pub async fn revoke(&self, context: &AuthContext, id: &str) -> Result<(), ApiKeyError> {
        Self::session_only(context)?;
        if !is_id(id) && !is_key_id(id) {
            return Err(ApiKeyError::NotFound);
        }
        self.repository
            .revoke(
                &context.tenant_id,
                &context.user_id,
                id,
                truncate_to_micros(self.clock.now()),
            )
            .await?;
        self.audited(context, id);
        Ok(())
    }
}

fn too_far(now: SystemTime, at: SystemTime) -> bool {
    let limit = now + Duration::from_secs(KEY_LIFETIME_MAX_DAYS as u64 * 24 * 3600);
    at > limit
}

fn is_key_id(text: &str) -> bool {
    text.len() == tracersaurus_domain::ID_LEN
        && text.bytes().all(|b| matches!(b, b'a'..=b'z' | b'2'..=b'7'))
}

/// Authenticates a key sent as `X-API-Key`.
pub struct KeyAuthenticator {
    repository: Arc<dyn ApiKeyRepository>,
    clock: Arc<dyn Clock>,
    max_staleness: Duration,
}

impl KeyAuthenticator {
    pub fn new(
        repository: Arc<dyn ApiKeyRepository>,
        clock: Arc<dyn Clock>,
        max_staleness: Duration,
    ) -> Self {
        Self {
            repository,
            clock,
            max_staleness,
        }
    }

    /// `Unauthorized` for every bad key: malformed, unknown, wrong secret,
    /// expired, revoked, an owner without a recent login, or a `demo` key
    /// outside dev mode. `Unavailable` when the check could not be made.
    pub async fn authenticate(&self, key: &str) -> Result<AuthContext, AuthError> {
        let (id, secret) = parse_api_key(key).ok_or(AuthError::Unauthorized)?;
        let now = self.clock.now();
        let owner = self
            .repository
            .authenticate(id, secret, now)
            .await
            .map_err(|_| AuthError::Unavailable)?
            .ok_or(AuthError::Unauthorized)?;
        if owner.tenant.as_str() == DEV_TENANT_NAME {
            return Err(AuthError::Unauthorized);
        }
        let stale = now
            .duration_since(owner.owner_seen_at)
            .is_ok_and(|age| age > self.max_staleness);
        if stale {
            return Err(AuthError::Unauthorized);
        }
        Ok(AuthContext {
            method: AuthMethod::ApiKey,
            tenant_id: owner.tenant_id,
            tenant: owner.tenant,
            user_id: owner.user_id,
            subject: owner.subject,
            display_name: owner.display_name,
            role: owner.key_role.lower(owner.owner_role),
            api_key_id: Some(owner.key_id),
        })
    }
}
