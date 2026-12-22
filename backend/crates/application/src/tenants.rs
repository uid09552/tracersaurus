//! Tenant provisioning (ADR 0015): create a tenant and list tenants.

use std::{fmt, future::Future, pin::Pin, sync::Arc};

use tracersaurus_domain::{
    TenantDisplayName, TenantDisplayNameError, TenantId, TenantName, TenantNameError,
};

use crate::ports::{AuditAction, AuditEvent, AuditLog};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// A registered tenant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    pub id: TenantId,
    pub name: TenantName,
    pub display_name: Option<String>,
    /// When it was registered: UTC, RFC 3339 (`2026-12-13T08:30:00Z`).
    pub created_at: String,
}

/// A tenant to register.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTenant {
    pub name: TenantName,
    pub display_name: Option<TenantDisplayName>,
}

/// Why the store could not do its work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TenantStoreError {
    /// A tenant with this name exists.
    AlreadyExists,
    /// The database could not be reached or the query failed. The cause is in the log.
    Unavailable,
}

/// Where tenants are kept. Not tenant-scoped: it is the list of tenants itself.
pub trait TenantRepository: Send + Sync {
    fn create<'a>(&'a self, tenant: &'a NewTenant) -> Fut<'a, Result<Tenant, TenantStoreError>>;
    /// All tenants, oldest first.
    fn list(&self) -> Fut<'_, Result<Vec<Tenant>, TenantStoreError>>;
}

/// Why a tenant could not be created.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateTenantError {
    InvalidName(TenantNameError),
    InvalidDisplayName(TenantDisplayNameError),
    AlreadyExists,
    Unavailable,
}

impl fmt::Display for CreateTenantError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName(error) => error.fmt(f),
            Self::InvalidDisplayName(error) => error.fmt(f),
            Self::AlreadyExists => f.write_str("tenant already exists"),
            Self::Unavailable => f.write_str("the database is not available"),
        }
    }
}

impl std::error::Error for CreateTenantError {}

/// Checks a name and display name without touching the store, so a command can
/// refuse bad input before it connects to anything.
pub fn validate(name: &str, display_name: Option<&str>) -> Result<(), CreateTenantError> {
    TenantName::new(name).map_err(CreateTenantError::InvalidName)?;
    display_name
        .map(TenantDisplayName::new)
        .transpose()
        .map_err(CreateTenantError::InvalidDisplayName)?;
    Ok(())
}

/// Creates the tenant `demo` of dev mode if it is missing: `Some` when this
/// call created it, `None` when it already existed. Not audited as an
/// operator action; dev mode logs its own warnings.
pub async fn ensure_dev_tenant(
    repository: &dyn TenantRepository,
) -> Result<Option<Tenant>, TenantStoreError> {
    let tenant = NewTenant {
        name: TenantName::dev(),
        display_name: None,
    };
    match repository.create(&tenant).await {
        Ok(created) => Ok(Some(created)),
        Err(TenantStoreError::AlreadyExists) => Ok(None),
        Err(other) => Err(other),
    }
}

/// The tenant use cases.
#[derive(Clone)]
pub struct Tenants {
    repository: Arc<dyn TenantRepository>,
    audit: Arc<dyn AuditLog>,
}

impl Tenants {
    pub fn new(repository: Arc<dyn TenantRepository>, audit: Arc<dyn AuditLog>) -> Self {
        Self { repository, audit }
    }

    /// Registers a tenant and records `tenant.created` in the audit log, with
    /// `operator` as the acting user. A refused attempt is audited as a
    /// failure, without the rejected text.
    pub async fn create(
        &self,
        name: &str,
        display_name: Option<&str>,
        operator: &str,
    ) -> Result<Tenant, CreateTenantError> {
        let result = self.try_create(name, display_name).await;
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: result.is_ok(),
            tenant_id: result.as_ref().ok().map(|t| t.id.to_string()),
            user: Some(operator.to_owned()),
            trace_id: None,
            resource: Some("tenant".to_owned()),
            resource_id: result.as_ref().ok().map(|t| t.name.to_string()),
        });
        result
    }

    async fn try_create(
        &self,
        name: &str,
        display_name: Option<&str>,
    ) -> Result<Tenant, CreateTenantError> {
        validate(name, display_name)?;
        let new = NewTenant {
            name: TenantName::new(name).map_err(CreateTenantError::InvalidName)?,
            display_name: display_name
                .map(TenantDisplayName::new)
                .transpose()
                .map_err(CreateTenantError::InvalidDisplayName)?,
        };
        self.repository
            .create(&new)
            .await
            .map_err(|error| match error {
                TenantStoreError::AlreadyExists => CreateTenantError::AlreadyExists,
                TenantStoreError::Unavailable => CreateTenantError::Unavailable,
            })
    }

    /// All tenants, oldest first.
    pub async fn list(&self) -> Result<Vec<Tenant>, TenantStoreError> {
        self.repository.list().await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct Fake {
        rows: Mutex<Vec<Tenant>>,
        down: bool,
    }

    impl TenantRepository for Fake {
        fn create<'a>(
            &'a self,
            tenant: &'a NewTenant,
        ) -> Fut<'a, Result<Tenant, TenantStoreError>> {
            Box::pin(async move {
                if self.down {
                    return Err(TenantStoreError::Unavailable);
                }
                let mut rows = self
                    .rows
                    .lock()
                    .map_err(|_| TenantStoreError::Unavailable)?;
                if rows.iter().any(|t| t.name == tenant.name) {
                    return Err(TenantStoreError::AlreadyExists);
                }
                let id = TenantId::new(&format!("00000000-0000-4000-8000-{:012}", rows.len()))
                    .map_err(|_| TenantStoreError::Unavailable)?;
                let created = Tenant {
                    id,
                    name: tenant.name.clone(),
                    display_name: tenant.display_name.as_ref().map(|d| d.as_str().to_owned()),
                    created_at: "2026-12-13T08:30:00Z".to_owned(),
                };
                rows.push(created.clone());
                Ok(created)
            })
        }

        fn list(&self) -> Fut<'_, Result<Vec<Tenant>, TenantStoreError>> {
            Box::pin(async move {
                self.rows
                    .lock()
                    .map(|rows| rows.clone())
                    .map_err(|_| TenantStoreError::Unavailable)
            })
        }
    }

    #[derive(Default)]
    struct Recorder(Mutex<Vec<AuditEvent>>);

    impl AuditLog for Recorder {
        fn record(&self, event: &AuditEvent) {
            if let Ok(mut events) = self.0.lock() {
                events.push(event.clone());
            }
        }
    }

    fn setup(down: bool) -> (Tenants, Arc<Recorder>, Arc<Fake>) {
        let fake = Arc::new(Fake {
            down,
            ..Fake::default()
        });
        let audit = Arc::new(Recorder::default());
        (Tenants::new(fake.clone(), audit.clone()), audit, fake)
    }

    fn events(audit: &Recorder) -> Vec<AuditEvent> {
        audit.0.lock().map(|e| e.clone()).unwrap_or_default()
    }

    #[tokio::test]
    async fn creates_a_tenant_and_audits_it() {
        let (tenants, audit, _) = setup(false);
        let created = tenants.create("acme", Some("Acme Inc"), "ops").await;
        let created = created.ok();
        assert_eq!(created.as_ref().map(|t| t.name.as_str()), Some("acme"));
        assert_eq!(
            created.as_ref().and_then(|t| t.display_name.as_deref()),
            Some("Acme Inc")
        );
        let events = events(&audit);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].action, AuditAction::Write);
        assert!(events[0].success);
        assert_eq!(events[0].user.as_deref(), Some("ops"));
        assert_eq!(events[0].resource.as_deref(), Some("tenant"));
        assert_eq!(events[0].resource_id.as_deref(), Some("acme"));
        assert_eq!(
            events[0].tenant_id.as_deref(),
            created.map(|t| t.id.to_string()).as_deref()
        );
    }

    #[tokio::test]
    async fn a_duplicate_name_is_refused_and_changes_nothing() {
        let (tenants, audit, fake) = setup(false);
        assert!(tenants.create("acme", None, "ops").await.is_ok());
        assert_eq!(
            tenants.create("acme", Some("Other"), "ops").await,
            Err(CreateTenantError::AlreadyExists)
        );
        assert_eq!(fake.rows.lock().map(|r| r.len()).unwrap_or(0), 1);
        let events = events(&audit);
        assert!(events[0].success);
        assert!(!events[1].success);
    }

    #[tokio::test]
    async fn bad_names_never_reach_the_store() {
        let (tenants, audit, fake) = setup(false);
        for (name, expected) in [
            ("demo", TenantNameError::DevModeOnly),
            ("admin", TenantNameError::Reserved),
            ("_acme", TenantNameError::Shape),
        ] {
            assert_eq!(
                tenants.create(name, None, "ops").await,
                Err(CreateTenantError::InvalidName(expected))
            );
        }
        assert_eq!(
            tenants.create("acme", Some(&"x".repeat(201)), "ops").await,
            Err(CreateTenantError::InvalidDisplayName(
                TenantDisplayNameError
            ))
        );
        assert!(fake.rows.lock().map(|r| r.is_empty()).unwrap_or(false));
        let events = events(&audit);
        assert_eq!(events.len(), 4);
        assert!(events.iter().all(|e| !e.success && e.resource_id.is_none()));
    }

    #[tokio::test]
    async fn a_store_outage_is_reported() {
        let (tenants, _, _) = setup(true);
        assert_eq!(
            tenants.create("acme", None, "ops").await,
            Err(CreateTenantError::Unavailable)
        );
    }

    #[tokio::test]
    async fn the_dev_tenant_is_created_once() {
        let (_, _, fake) = setup(false);
        let first = ensure_dev_tenant(fake.as_ref()).await;
        assert_eq!(
            first.ok().flatten().map(|t| t.name.to_string()).as_deref(),
            Some("demo")
        );
        assert_eq!(ensure_dev_tenant(fake.as_ref()).await, Ok(None));
        assert_eq!(fake.rows.lock().map(|r| r.len()).unwrap_or(0), 1);
        let (_, _, down) = setup(true);
        assert_eq!(
            ensure_dev_tenant(down.as_ref()).await,
            Err(TenantStoreError::Unavailable)
        );
    }

    #[tokio::test]
    async fn lists_tenants_oldest_first() {
        let (tenants, _, _) = setup(false);
        assert!(tenants.create("acme", None, "ops").await.is_ok());
        assert!(tenants.create("globex", None, "ops").await.is_ok());
        let names: Vec<String> = tenants
            .list()
            .await
            .unwrap_or_default()
            .iter()
            .map(|t| t.name.to_string())
            .collect();
        assert_eq!(names, ["acme", "globex"]);
    }
}
