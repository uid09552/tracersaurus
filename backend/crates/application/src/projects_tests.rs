//! Use-case tests for projects (REQ-PROJ-001 to 005), against the in-memory repository.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tracersaurus_domain::{Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditAction, AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, ProjectError, ProjectPatch, Projects},
    testing::InMemoryProjects,
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";

#[derive(Default)]
struct Events(Mutex<Vec<AuditEvent>>);

impl AuditLog for Events {
    fn record(&self, event: &AuditEvent) {
        self.0.lock().expect("lock").push(event.clone());
    }
}

fn context(tenant: &str, name: &str) -> AuthContext {
    AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(tenant).expect("id"),
        tenant: TenantName::new(name).expect("name"),
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
    }
}

struct World {
    projects: Projects,
    clock: Arc<Mutex<SystemTime>>,
    events: Arc<Events>,
}

fn world() -> World {
    let clock = Arc::new(Mutex::new(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let events = Arc::new(Events::default());
    struct Tick(Arc<Mutex<SystemTime>>);
    impl crate::ports::Clock for Tick {
        fn now(&self) -> SystemTime {
            *self.0.lock().expect("lock")
        }
    }
    let _ = FixedClock(UNIX_EPOCH);
    let projects = Projects::new(
        Arc::new(InMemoryProjects::default()),
        Arc::new(Tick(clock.clone())),
        events.clone(),
    );
    World {
        projects,
        clock,
        events,
    }
}

fn new(name: &str) -> NewProject {
    NewProject {
        name: name.to_owned(),
        description: None,
        labels: vec![],
        stages: None,
    }
}

fn problems(error: ProjectError) -> Vec<String> {
    match error {
        ProjectError::Invalid(problems) => problems.into_iter().map(|p| p.pointer).collect(),
        other => vec![format!("not Invalid: {other:?}")],
    }
}

#[tokio::test]
async fn a_project_gets_the_default_stages() {
    // REQ-PROJ-001
    let w = world();
    let acme = context(ACME, "acme");
    let mut input = new("shop");
    input.labels = vec!["payments".to_owned(), "web".to_owned()];
    let created = w.projects.create(&acme, input).await.expect("create");
    assert_eq!(created.project.name, "shop");
    assert_eq!(created.project.labels, ["payments", "web"]);
    assert!(!created.project.archived);
    let names: Vec<_> = created
        .stages
        .iter()
        .map(|s| (s.name.as_str(), s.release_of_record))
        .collect();
    assert_eq!(names, [("dev", false), ("qa", false), ("prod", true)]);
}

#[tokio::test]
async fn given_stages_are_used_and_the_last_is_release_of_record() {
    // REQ-PROJ-002
    let w = world();
    let mut input = new("billing");
    input.stages = Some(vec![
        "int".to_owned(),
        "alpha".to_owned(),
        "live".to_owned(),
    ]);
    let created = w
        .projects
        .create(&context(ACME, "acme"), input)
        .await
        .expect("create");
    let flags: Vec<_> = created
        .stages
        .iter()
        .map(|s| (s.name.as_str(), s.release_of_record))
        .collect();
    assert_eq!(flags, [("int", false), ("alpha", false), ("live", true)]);
}

#[tokio::test]
async fn the_creator_and_time_are_recorded() {
    let w = world();
    let created = w
        .projects
        .create(&context(ACME, "acme"), new("shop"))
        .await
        .expect("create");
    assert_eq!(
        created.project.created_at,
        UNIX_EPOCH + Duration::from_secs(1_800_000_000)
    );
    assert_eq!(created.project.created_by.id, "user-in-acme");
    assert_eq!(created.project.created_by.display_name, "Release Manager");
    assert_eq!(created.project.updated_at, None);
}

#[tokio::test]
async fn names_are_unique_per_tenant() {
    // REQ-PROJ-003
    let w = world();
    let acme = context(ACME, "acme");
    w.projects.create(&acme, new("shop")).await.expect("first");
    assert_eq!(
        w.projects.create(&acme, new("shop")).await.unwrap_err(),
        ProjectError::Conflict
    );
    // Case-sensitive: another spelling is another project.
    w.projects
        .create(&acme, new("Shop"))
        .await
        .expect("other case");
    // Another tenant may use the name.
    w.projects
        .create(&context(OTHER, "globex"), new("shop"))
        .await
        .expect("other tenant");
}

#[tokio::test]
async fn invalid_input_lists_every_field() {
    // REQ-PROJ-004
    let w = world();
    let acme = context(ACME, "acme");
    let mut input = new(" bad");
    input.labels = vec!["Payments!".to_owned()];
    input.stages = Some(vec!["qa".to_owned(), "qa".to_owned()]);
    input.description = Some("x".repeat(2001));
    let found = problems(w.projects.create(&acme, input).await.unwrap_err());
    assert_eq!(found, ["/name", "/description", "/labels/0", "/stages"]);
}

#[tokio::test]
async fn a_project_is_read_back_and_foreign_ones_are_not_found() {
    let w = world();
    let created = w
        .projects
        .create(&context(ACME, "acme"), new("shop"))
        .await
        .expect("create");
    let id = created.project.id.clone();
    let read = w
        .projects
        .get(&context(ACME, "acme"), &id)
        .await
        .expect("get");
    assert_eq!(read, created.project);
    // Another tenant gets the answer for a missing project.
    assert_eq!(
        w.projects
            .get(&context(OTHER, "globex"), &id)
            .await
            .unwrap_err(),
        ProjectError::NotFound
    );
    assert_eq!(
        w.projects
            .get(
                &context(ACME, "acme"),
                "00000000-0000-4000-8000-000000000000"
            )
            .await
            .unwrap_err(),
        ProjectError::NotFound
    );
    assert_eq!(
        w.projects
            .get(&context(ACME, "acme"), "not-an-id")
            .await
            .unwrap_err(),
        ProjectError::NotFound
    );
}

#[tokio::test]
async fn an_update_renames_relabels_and_archives() {
    // REQ-PROJ-005
    let w = world();
    let acme = context(ACME, "acme");
    let created = w
        .projects
        .create(&acme, new("shop"))
        .await
        .expect("create")
        .project;
    *w.clock.lock().expect("lock") += Duration::from_secs(60);
    let patch = ProjectPatch {
        name: Some("store".to_owned()),
        description: Some("The web shop".to_owned()),
        labels: Some(vec!["web".to_owned()]),
        archived: Some(true),
    };
    let updated = w
        .projects
        .update(&acme, &created.id, Some(&created.etag()), patch)
        .await
        .expect("update");
    assert_eq!(updated.name, "store");
    assert_eq!(updated.description.as_deref(), Some("The web shop"));
    assert_eq!(updated.labels, ["web"]);
    assert!(updated.archived);
    assert_eq!(
        updated.updated_at,
        Some(UNIX_EPOCH + Duration::from_secs(1_800_000_060))
    );
    assert_ne!(updated.etag(), created.etag());
    // An archived project can still be read.
    assert!(
        w.projects
            .get(&acme, &created.id)
            .await
            .expect("get")
            .archived
    );
}

#[tokio::test]
async fn an_update_needs_the_current_etag() {
    let w = world();
    let acme = context(ACME, "acme");
    let created = w
        .projects
        .create(&acme, new("shop"))
        .await
        .expect("create")
        .project;
    let rename = || ProjectPatch {
        name: Some("store".to_owned()),
        ..ProjectPatch::default()
    };
    // Missing: 428. Stale: 412. Malformed (`*`, weak, unquoted): 400.
    assert_eq!(
        w.projects
            .update(&acme, &created.id, None, rename())
            .await
            .unwrap_err(),
        ProjectError::PreconditionRequired
    );
    assert_eq!(
        w.projects
            .update(&acme, &created.id, Some("\"0\""), rename())
            .await
            .unwrap_err(),
        ProjectError::PreconditionFailed
    );
    for bad in ["*", "W/\"1\"", "1", "\"\""] {
        assert_eq!(
            w.projects
                .update(&acme, &created.id, Some(bad), rename())
                .await
                .unwrap_err(),
            ProjectError::BadIfMatch,
            "{bad}"
        );
    }
    // The current one works once; the next update with the old one is stale.
    let first = w
        .projects
        .update(&acme, &created.id, Some(&created.etag()), rename())
        .await;
    assert!(first.is_ok());
    let again = w
        .projects
        .update(
            &acme,
            &created.id,
            Some(&created.etag()),
            ProjectPatch {
                name: Some("x".into()),
                ..ProjectPatch::default()
            },
        )
        .await;
    assert_eq!(again.unwrap_err(), ProjectError::PreconditionFailed);
}

#[tokio::test]
async fn the_resource_is_checked_before_the_etag_and_the_etag_before_the_body() {
    let w = world();
    let acme = context(ACME, "acme");
    let created = w
        .projects
        .create(&acme, new("shop"))
        .await
        .expect("create")
        .project;
    let invalid = ProjectPatch {
        name: Some(" bad".to_owned()),
        ..ProjectPatch::default()
    };
    // An unknown or foreign ID is 404 whatever If-Match holds.
    assert_eq!(
        w.projects
            .update(
                &context(OTHER, "globex"),
                &created.id,
                Some("*"),
                invalid.clone()
            )
            .await
            .unwrap_err(),
        ProjectError::NotFound
    );
    // A missing If-Match is 428 even when the body is invalid.
    assert_eq!(
        w.projects
            .update(&acme, &created.id, None, invalid.clone())
            .await
            .unwrap_err(),
        ProjectError::PreconditionRequired
    );
    // With the right ETag the body is judged.
    let found = problems(
        w.projects
            .update(&acme, &created.id, Some(&created.etag()), invalid)
            .await
            .unwrap_err(),
    );
    assert_eq!(found, ["/name"]);
}

#[tokio::test]
async fn an_empty_update_is_invalid() {
    let w = world();
    let acme = context(ACME, "acme");
    let created = w
        .projects
        .create(&acme, new("shop"))
        .await
        .expect("create")
        .project;
    let found = problems(
        w.projects
            .update(
                &acme,
                &created.id,
                Some(&created.etag()),
                ProjectPatch::default(),
            )
            .await
            .unwrap_err(),
    );
    assert_eq!(found, [""]);
}

#[tokio::test]
async fn renaming_to_a_taken_name_conflicts() {
    let w = world();
    let acme = context(ACME, "acme");
    w.projects.create(&acme, new("shop")).await.expect("first");
    let second = w
        .projects
        .create(&acme, new("cart"))
        .await
        .expect("second")
        .project;
    let patch = ProjectPatch {
        name: Some("shop".to_owned()),
        ..ProjectPatch::default()
    };
    assert_eq!(
        w.projects
            .update(&acme, &second.id, Some(&second.etag()), patch)
            .await
            .unwrap_err(),
        ProjectError::Conflict
    );
}

#[tokio::test]
async fn writes_are_audited_without_the_data() {
    let w = world();
    let acme = context(ACME, "acme");
    let created = w
        .projects
        .create(&acme, new("shop"))
        .await
        .expect("create")
        .project;
    let patch = ProjectPatch {
        archived: Some(true),
        ..ProjectPatch::default()
    };
    w.projects
        .update(&acme, &created.id, Some(&created.etag()), patch)
        .await
        .expect("update");
    let events = w.events.0.lock().expect("lock");
    assert_eq!(events.len(), 2);
    for event in events.iter() {
        assert_eq!(event.action, AuditAction::Write);
        assert!(event.success);
        assert_eq!(event.resource.as_deref(), Some("project"));
        assert_eq!(event.resource_id.as_deref(), Some(created.id.as_str()));
        assert_eq!(event.tenant_id.as_deref(), Some(ACME));
        assert_eq!(event.user.as_deref(), Some("user-in-acme"));
    }
}
