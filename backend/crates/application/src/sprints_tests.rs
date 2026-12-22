use std::{
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{Role, SprintSchedule, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::Actor,
    sprints::{SprintChange, SprintError, SprintRepository, SprintState, Sprints},
};

const TENANT: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const OTHER: &str = "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbbb";
const PROJECT: &str = "11111111-1111-4111-8111-111111111111";

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct Store(Mutex<SprintState>);
struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

impl SprintRepository for Store {
    fn load<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
    ) -> Fut<'a, Result<Option<SprintState>, SprintError>> {
        Box::pin(async move {
            if tenant.as_str() != TENANT || project != PROJECT {
                return Ok(None);
            }
            Ok(Some(self.0.lock().unwrap().clone()))
        })
    }

    fn replace<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a str,
        revision: Option<i64>,
        schedule: SprintSchedule,
        _: Actor,
    ) -> Fut<'a, Result<SprintState, SprintError>> {
        Box::pin(async move {
            let mut state = self.0.lock().unwrap();
            if state.revision != revision {
                return Err(SprintError::PreconditionFailed);
            }
            state.revision = Some(state.revision.unwrap_or(0) + 1);
            state.schedule = Some(schedule);
            Ok(state.clone())
        })
    }
}

fn context(tenant: &str) -> AuthContext {
    AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(tenant).unwrap(),
        tenant: TenantName::new("acme").unwrap(),
        user_id: "user".into(),
        subject: "subject".into(),
        display_name: "User".into(),
        role: Role::User,
        api_key_id: None,
    }
}

#[tokio::test]
async fn create_checks_etag_tenant_and_returns_a_new_etag() {
    let store = Arc::new(Store(Mutex::new(SprintState {
        archived: false,
        schedule: None,
        revision: None,
    })));
    let service = Sprints::new(
        store,
        Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_799_539_200))),
        Arc::new(Quiet),
    );
    let me = context(TENANT);
    let empty = service.get(&me, PROJECT).await.unwrap();
    let change = SprintChange::Create {
        start_date: "2027-01-06".into(),
        start_number: 4,
        cycle_weeks: 3,
        months: 1,
    };
    assert_eq!(
        service.change(&me, PROJECT, None, change.clone()).await,
        Err(SprintError::PreconditionRequired)
    );
    assert_eq!(
        service
            .change(&context(OTHER), PROJECT, Some(&empty.etag), change.clone())
            .await,
        Err(SprintError::NotFound)
    );
    let created = service
        .change(&me, PROJECT, Some(&empty.etag), change.clone())
        .await
        .unwrap();
    assert_ne!(created.etag, empty.etag);
    assert_eq!(created.schedule.unwrap().end_exclusive(), "2027-02-06");
    assert_eq!(
        service
            .change(&me, PROJECT, Some(&empty.etag), change)
            .await,
        Err(SprintError::PreconditionFailed)
    );
}
