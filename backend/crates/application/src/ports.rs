//! Ports: what use cases need from the outside world, as traits that
//! infrastructure implements.

use std::{future::Future, pin::Pin, time::SystemTime};

/// The current time. Use cases read time only through this port, so tests and
/// the golden dataset can fix it (`recordedAt`, the default `actualAt`, "late").
pub trait Clock: Send + Sync {
    /// The current instant (UTC; `SystemTime` carries no time zone).
    fn now(&self) -> SystemTime;
}

/// Whether the service can do its work: the database is reachable and its
/// migrations are applied. Behind `/readyz`; liveness (`/healthz`) never asks it.
pub trait Readiness: Send + Sync {
    /// `true` when the service is ready to take traffic. Never returns an
    /// error: any failure to find out means "not ready".
    fn is_ready(&self) -> Pin<Box<dyn Future<Output = bool> + Send + '_>>;
}

/// Checks a bearer token (signature, issuer, audience, times, lifetime) and
/// returns its claims. Everything in the claims is trusted only after this
/// returns `Ok`.
pub trait TokenVerifier: Send + Sync {
    /// `Unauthorized` for a token that is not valid, `Unavailable` when the
    /// keys to check it cannot be had. Never `Forbidden`.
    fn verify<'a>(
        &'a self,
        token: &'a str,
    ) -> Pin<Box<dyn Future<Output = Result<serde_json::Value, crate::auth::AuthError>> + Send + 'a>>;
}

/// What happened in an audited event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuditAction {
    /// A user or API key authenticated.
    Login,
    /// A request was refused: bad credentials, wrong role, wrong tenant.
    Denied,
    /// Data was created, changed or removed.
    Write,
}

impl AuditAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Denied => "denied",
            Self::Write => "write",
        }
    }
}

/// One audit event. It names who, what and where, never the data itself: no
/// tokens, keys, SBOM contents or request bodies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub action: AuditAction,
    /// `true` when the action went through, `false` when it failed or was refused.
    pub success: bool,
    pub tenant_id: Option<String>,
    pub user: Option<String>,
    /// The request's trace id, to find the matching request log line.
    pub trace_id: Option<String>,
    /// What was acted on, as a stable name such as `project` or `api_key`.
    pub resource: Option<String>,
    /// The resource's id, if it has one.
    pub resource_id: Option<String>,
}

/// Where audit events go. Use cases record logins, denials and writes here.
pub trait AuditLog: Send + Sync {
    fn record(&self, event: &AuditEvent);
}

/// A clock that always returns the same instant, for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedClock(pub SystemTime);

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fixed_clock_returns_its_instant() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let clock = FixedClock(at);
        assert_eq!(clock.now(), at);
        assert_eq!(clock.now(), at);
    }

    #[test]
    fn clock_is_usable_as_a_trait_object() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(42);
        let clock: Box<dyn Clock> = Box::new(FixedClock(at));
        assert_eq!(clock.now(), at);
    }
}
