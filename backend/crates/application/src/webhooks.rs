//! Webhooks of a project (docs/designs/webhooks.md, ADR 0028, REQ-WHK-001 to
//! 004, 008, 009 and 011).
//!
//! A `user` or `viewer` reads. Creating, changing and deleting need a logged-in
//! session, as for API keys: a leaked pipeline key must not set up a lasting
//! outflow of data. The address is a secret: it goes into the store and comes
//! out of it only for the worker; no answer, error or audit entry holds it.
//! Deliveries are stored by whoever records a stage event, in the same
//! transaction.

use std::{
    collections::HashSet,
    fmt,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tracersaurus_domain::{
    DeliveryFailure, FieldProblem, TenantId, WebhookAddress, WebhookEventType, WebhookPolicy,
    check_name, truncate_to_micros, unix_micros,
};

use crate::read_only::{ArchivedProjects, Owner};
use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::{Actor, is_id, well_formed},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A project has at most this many webhooks.
pub const WEBHOOKS_PER_PROJECT_MAX: usize = 5;
/// A webhook has at most this many waiting deliveries; further ones are stored
/// as failed.
pub const WAITING_DELIVERIES_MAX: usize = 1000;
/// Attempts of one delivery, the first one included.
pub const DELIVERY_ATTEMPTS_MAX: i32 = 10;
/// Deliveries are listed for this long and then deleted.
pub const DELIVERY_DAYS: u64 = 30;

/// A webhook as answers show it: without its address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookItem {
    pub id: String,
    pub project_id: String,
    pub name: String,
    /// The host of the address, with the port unless it is 443.
    pub host: String,
    pub events: Vec<WebhookEventType>,
    pub active: bool,
    /// Set when the webhook switched itself off.
    pub paused_at: Option<SystemTime>,
    pub created_at: SystemTime,
    pub created_by: Actor,
    pub updated_at: Option<SystemTime>,
}

impl WebhookItem {
    /// The strong validator: `updated_at` moves on every change. Quoted.
    pub fn etag(&self) -> String {
        format!(
            "\"{}\"",
            unix_micros(self.updated_at.unwrap_or(self.created_at))
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryState {
    Waiting,
    Succeeded,
    Failed,
}

impl DeliveryState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "waiting" => Some(Self::Waiting),
            "succeeded" => Some(Self::Succeeded),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryItem {
    pub id: String,
    pub event_type: WebhookEventType,
    pub stage_event_id: String,
    pub state: DeliveryState,
    pub attempts: u32,
    pub last_status_code: Option<u16>,
    pub last_error: Option<DeliveryFailure>,
    pub created_at: SystemTime,
    pub finished_at: Option<SystemTime>,
}

impl DeliveryItem {
    /// The value the list is ordered by: microseconds since the epoch.
    pub fn sort_key(&self) -> String {
        unix_micros(self.created_at).to_string()
    }
}

/// What a caller sends. Not `Debug`: the address is a secret.
#[derive(Clone)]
pub struct NewWebhook {
    pub name: String,
    pub url: String,
    pub events: Vec<String>,
    pub active: Option<bool>,
}

/// What a caller changes; `None` stays as it is. Not `Debug`, as above.
#[derive(Clone, Default)]
pub struct WebhookPatch {
    pub name: Option<String>,
    pub url: Option<String>,
    pub events: Option<Vec<String>>,
    pub active: Option<bool>,
}

/// A webhook to store, after the rules were checked.
#[derive(Debug, Clone)]
pub struct WebhookRecord {
    pub project_id: String,
    pub name: String,
    pub address: WebhookAddress,
    pub events: Vec<WebhookEventType>,
    pub active: bool,
    pub actor: Actor,
    pub at: SystemTime,
}

#[derive(Debug, Clone)]
pub struct WebhookChange {
    pub name: Option<String>,
    pub address: Option<WebhookAddress>,
    pub events: Option<Vec<WebhookEventType>>,
    /// `Some(true)` also clears `paused_at` and the count of failures.
    pub active: Option<bool>,
    pub actor: Actor,
    pub at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookError {
    /// A rule is broken (422).
    Invalid(Vec<FieldProblem>),
    /// An API key may not change webhooks (403).
    Forbidden,
    /// Unknown, or in another tenant: one answer (404).
    NotFound,
    /// The name is taken in this project (409).
    NameTaken,
    /// The project has all the webhooks it may have (409).
    TooMany,
    /// The project is archived and takes no writes (409).
    ProjectArchived,
    /// The operator allows no host (409 `webhooks-disabled`).
    Disabled,
    PreconditionRequired,
    BadIfMatch,
    PreconditionFailed,
    /// The cursor is not one the list made (400).
    BadCursor,
    /// The store cannot answer (503). The cause is in the log.
    Unavailable,
}

/// Where webhooks and their deliveries are kept. Every call is for one tenant;
/// a row of another tenant is never visible, even by ID.
pub trait WebhookRepository: ArchivedProjects {
    /// Whether the project is archived; `None` if it is not in the tenant.
    fn project_archived<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
    ) -> Fut<'a, Result<Option<bool>, WebhookError>>;

    /// Counts and inserts in one step: `TooMany` at
    /// [`WEBHOOKS_PER_PROJECT_MAX`], `NameTaken` for a name in use.
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: WebhookRecord,
    ) -> Fut<'a, Result<WebhookItem, WebhookError>>;

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<WebhookItem>, WebhookError>>;

    /// The project's webhooks by name then ID, after `after` (name and ID), at
    /// most `limit + 1`. `NotFound` if the project is not in the tenant.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<WebhookItem>, WebhookError>>;

    /// Applies `change` if the ETag is still `expected_etag`, in one step.
    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: WebhookChange,
    ) -> Fut<'a, Result<WebhookItem, WebhookError>>;

    /// Removes the webhook, its deliveries and their jobs.
    fn delete<'a>(&'a self, tenant: &'a TenantId, id: &'a str)
    -> Fut<'a, Result<(), WebhookError>>;

    /// Deliveries created at or after `since`, newest first, after `after`
    /// (creation micros and ID), at most `limit + 1`.
    fn deliveries<'a>(
        &'a self,
        tenant: &'a TenantId,
        webhook_id: &'a str,
        since: SystemTime,
        after: Option<(u64, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<DeliveryItem>, WebhookError>>;
}

/// Which addresses the operator allows.
pub trait AddressPolicy: Send + Sync {
    /// `false` while no host is allowed.
    fn enabled(&self) -> bool;
    /// The message says neither the address nor which hosts are allowed.
    fn check(&self, url: &str) -> Result<WebhookAddress, &'static str>;
}

impl AddressPolicy for WebhookPolicy {
    fn enabled(&self) -> bool {
        WebhookPolicy::enabled(self)
    }

    fn check(&self, url: &str) -> Result<WebhookAddress, &'static str> {
        WebhookPolicy::check(self, url)
    }
}

/// The signing secret of one webhook, `whsec_` and the key in base64. `Debug`
/// hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct SigningSecret(String);

impl SigningSecret {
    pub fn new(text: String) -> Self {
        Self(text)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SigningSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// Signing secrets are derived, never stored.
pub trait SigningSecrets: Send + Sync {
    /// `None` when no signing key is configured.
    fn secret(&self, tenant: &TenantId, webhook_id: &str) -> Option<SigningSecret>;
}

/// The new webhook and its secret, which is never available again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedWebhook {
    pub webhook: WebhookItem,
    pub secret: SigningSecret,
}

/// The webhook use cases.
pub struct Webhooks {
    repository: Arc<dyn WebhookRepository>,
    policy: Arc<dyn AddressPolicy>,
    secrets: Arc<dyn SigningSecrets>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

impl Webhooks {
    pub fn new(
        repository: Arc<dyn WebhookRepository>,
        policy: Arc<dyn AddressPolicy>,
        secrets: Arc<dyn SigningSecrets>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            repository,
            policy,
            secrets,
            clock,
            audit,
        }
    }

    /// Changing a webhook takes a logged-in session (as REQ-KEY-006).
    fn session_only(context: &AuthContext) -> Result<(), WebhookError> {
        if context.method == AuthMethod::ApiKey {
            return Err(WebhookError::Forbidden);
        }
        Ok(())
    }

    /// The ID only: never the address or the secret.
    fn audited(&self, context: &AuthContext, id: &str) {
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some("webhook".to_owned()),
            resource_id: Some(id.to_owned()),
        });
    }

    pub async fn create(
        &self,
        context: &AuthContext,
        project_id: &str,
        input: NewWebhook,
    ) -> Result<CreatedWebhook, WebhookError> {
        Self::session_only(context)?;
        if !is_id(project_id) {
            return Err(WebhookError::NotFound);
        }
        // The project first, so a foreign one is unknown whatever else is wrong.
        let archived = self
            .repository
            .project_archived(&context.tenant_id, project_id)
            .await?
            .ok_or(WebhookError::NotFound)?;
        if !self.policy.enabled() {
            return Err(WebhookError::Disabled);
        }
        if archived {
            return Err(WebhookError::ProjectArchived);
        }
        let mut problems = Vec::new();
        problems.extend(check_name("/name", &input.name));
        let address = self.address(&input.url, &mut problems);
        let events = event_types(&input.events, &mut problems);
        let Some(address) = address.filter(|_| problems.is_empty()) else {
            return Err(WebhookError::Invalid(problems));
        };
        let webhook = self
            .repository
            .create(
                &context.tenant_id,
                WebhookRecord {
                    project_id: project_id.to_owned(),
                    name: input.name,
                    address,
                    events,
                    active: input.active.unwrap_or(true),
                    actor: Actor::of(context),
                    at: truncate_to_micros(self.clock.now()),
                },
            )
            .await?;
        self.audited(context, &webhook.id);
        // Startup refuses allowed hosts without a signing key.
        let secret = self
            .secrets
            .secret(&context.tenant_id, &webhook.id)
            .ok_or(WebhookError::Unavailable)?;
        Ok(CreatedWebhook { webhook, secret })
    }

    fn address(&self, url: &str, problems: &mut Vec<FieldProblem>) -> Option<WebhookAddress> {
        self.policy
            .check(url)
            .map_err(|message| problems.push(problem("/url", message)))
            .ok()
    }

    pub async fn get(&self, context: &AuthContext, id: &str) -> Result<WebhookItem, WebhookError> {
        if !is_id(id) {
            return Err(WebhookError::NotFound);
        }
        self.repository
            .get(&context.tenant_id, id)
            .await?
            .ok_or(WebhookError::NotFound)
    }

    /// Up to `limit + 1` webhooks after `after` (name and ID).
    pub async fn list(
        &self,
        context: &AuthContext,
        project_id: &str,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Result<Vec<WebhookItem>, WebhookError> {
        if !is_id(project_id) {
            return Err(WebhookError::NotFound);
        }
        if after.as_ref().is_some_and(|(_, id)| !is_id(id)) {
            return Err(WebhookError::BadCursor);
        }
        self.repository
            .list(&context.tenant_id, project_id, after, limit)
            .await
    }

    /// `if_match` is the raw header value, if the request had one.
    pub async fn update(
        &self,
        context: &AuthContext,
        id: &str,
        if_match: Option<&str>,
        patch: WebhookPatch,
    ) -> Result<WebhookItem, WebhookError> {
        Self::session_only(context)?;
        let current = self.get(context, id).await?;
        let expected = if_match.ok_or(WebhookError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(WebhookError::BadIfMatch);
        }
        if expected != current.etag() {
            return Err(WebhookError::PreconditionFailed);
        }
        let mut problems = Vec::new();
        if patch.name.is_none()
            && patch.url.is_none()
            && patch.events.is_none()
            && patch.active.is_none()
        {
            problems.push(problem("", "at least one field"));
        }
        if let Some(name) = &patch.name {
            problems.extend(check_name("/name", name));
        }
        let address = patch
            .url
            .as_deref()
            .and_then(|url| self.address(url, &mut problems));
        let events = patch
            .events
            .as_deref()
            .map(|events| event_types(events, &mut problems));
        if !problems.is_empty() {
            return Err(WebhookError::Invalid(problems));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Webhook(id))
            .await
            .map_err(|_| WebhookError::Unavailable)?
        {
            return Err(WebhookError::ProjectArchived);
        }
        // The ETag is the update time, so it must move on every update.
        let last = current.updated_at.unwrap_or(current.created_at);
        let at = truncate_to_micros(self.clock.now()).max(last + Duration::from_micros(1));
        let updated = self
            .repository
            .update(
                &context.tenant_id,
                id,
                expected,
                WebhookChange {
                    name: patch.name,
                    address,
                    events,
                    active: patch.active,
                    actor: Actor::of(context),
                    at,
                },
            )
            .await?;
        self.audited(context, id);
        Ok(updated)
    }

    pub async fn delete(&self, context: &AuthContext, id: &str) -> Result<(), WebhookError> {
        Self::session_only(context)?;
        if !is_id(id) {
            return Err(WebhookError::NotFound);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Webhook(id))
            .await
            .map_err(|_| WebhookError::Unavailable)?
        {
            return Err(WebhookError::ProjectArchived);
        }
        self.repository.delete(&context.tenant_id, id).await?;
        self.audited(context, id);
        Ok(())
    }

    /// Up to `limit + 1` deliveries of the last [`DELIVERY_DAYS`], newest
    /// first, after `after` (creation micros and ID).
    pub async fn deliveries(
        &self,
        context: &AuthContext,
        webhook_id: &str,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Result<Vec<DeliveryItem>, WebhookError> {
        self.get(context, webhook_id).await?;
        let after = after
            .map(|(micros, id)| match micros.parse::<u64>() {
                Ok(micros) if is_id(&id) => Ok((micros, id)),
                _ => Err(WebhookError::BadCursor),
            })
            .transpose()?;
        let since = self.clock.now() - Duration::from_secs(DELIVERY_DAYS * 24 * 3600);
        self.repository
            .deliveries(&context.tenant_id, webhook_id, since, after, limit)
            .await
    }
}

fn problem(pointer: &str, message: &str) -> FieldProblem {
    FieldProblem {
        pointer: pointer.to_owned(),
        message: message.to_owned(),
    }
}

/// One to three different known types.
fn event_types(names: &[String], problems: &mut Vec<FieldProblem>) -> Vec<WebhookEventType> {
    let mut seen = HashSet::new();
    if names.is_empty() || names.len() > 3 {
        problems.push(problem("/events", "one to three event types"));
        return Vec::new();
    }
    let mut types = Vec::new();
    for (index, name) in names.iter().enumerate() {
        match WebhookEventType::parse(name) {
            None => problems.push(problem(&format!("/events/{index}"), "unknown event type")),
            Some(found) if seen.insert(found.as_str()) => types.push(found),
            Some(_) => problems.push(problem("/events", "each event type at most once")),
        }
    }
    types
}
