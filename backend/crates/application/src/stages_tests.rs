//! Use-case tests for stages (REQ-STAGE-001 to 007), against the in-memory repository.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects},
    stages::{StageChange, StageError, StageItem, Stages},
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

struct World {
    projects: Projects,
    stages: Stages,
    events: Arc<Events>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let events = Arc::new(Events::default());
    World {
        projects: Projects::new(store.clone(), clock.clone(), events.clone()),
        stages: Stages::new(store, clock, events.clone()),
        events,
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
        api_key_id: None,
    }
}

async fn project(w: &World, name: &str, stages: Option<&[&str]>) -> String {
    let input = NewProject {
        name: name.to_owned(),
        description: None,
        labels: vec![],
        stages: stages.map(|s| s.iter().map(|n| (*n).to_owned()).collect()),
    };
    w.projects
        .create(&context(ACME, "acme"), input)
        .await
        .expect("project")
        .project
        .id
}

async fn list(w: &World, project: &str, archived: bool) -> Vec<StageItem> {
    w.stages
        .list(&context(ACME, "acme"), project, archived)
        .await
        .expect("list")
}

fn names(items: &[StageItem]) -> Vec<&str> {
    items.iter().map(|s| s.name.as_str()).collect()
}

fn flagged(items: &[StageItem]) -> Vec<&str> {
    items
        .iter()
        .filter(|s| s.release_of_record)
        .map(|s| s.name.as_str())
        .collect()
}

fn rename(name: &str) -> StageChange {
    StageChange {
        name: Some(name.to_owned()),
        ..StageChange::default()
    }
}

#[tokio::test]
async fn req_stage_001_stages_are_listed_in_order_with_the_flag() {
    let w = world();
    let p = project(&w, "shop", None).await;
    let items = list(&w, &p, false).await;
    assert_eq!(names(&items), ["dev", "qa", "prod"]);
    assert_eq!(
        items.iter().map(|s| s.position).collect::<Vec<_>>(),
        [0, 1, 2]
    );
    assert_eq!(flagged(&items), ["prod"]);
    assert!(items.iter().all(|s| s.project_id == p && !s.archived));
}

#[tokio::test]
async fn req_stage_002_a_stage_is_added_at_the_end_with_unique_names_and_a_limit() {
    let w = world();
    let acme = context(ACME, "acme");
    let p = project(&w, "shop", None).await;
    let added = w.stages.create(&acme, &p, "canary").await.expect("create");
    assert_eq!((added.position, added.release_of_record), (3, false));
    assert_eq!(
        names(&list(&w, &p, false).await),
        ["dev", "qa", "prod", "canary"]
    );
    assert_eq!(
        w.stages.create(&acme, &p, "QA").await,
        Err(StageError::Conflict(
            "a stage with this name already exists"
        ))
    );
    for i in 4..20 {
        w.stages
            .create(&acme, &p, &format!("s{i}"))
            .await
            .expect("create");
    }
    assert!(matches!(
        w.stages.create(&acme, &p, "one-too-many").await,
        Err(StageError::Invalid(_))
    ));
    // Archiving one makes room again.
    w.stages
        .update(
            &acme,
            &p,
            &added.id,
            StageChange {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await
        .expect("archive");
    assert!(w.stages.create(&acme, &p, "one-too-many").await.is_ok());
    assert!(matches!(
        w.stages.create(&acme, &p, " ").await,
        Err(StageError::Invalid(_))
    ));
}

#[tokio::test]
async fn req_stage_003_a_rename_keeps_the_id() {
    let w = world();
    let acme = context(ACME, "acme");
    let p = project(&w, "shop", None).await;
    let qa = list(&w, &p, false).await[1].clone();
    let renamed = w
        .stages
        .update(&acme, &p, &qa.id, rename("test"))
        .await
        .expect("rename");
    assert_eq!(
        (renamed.id.as_str(), renamed.name.as_str()),
        (qa.id.as_str(), "test")
    );
    assert_eq!(renamed.position, qa.position);
    assert!(renamed.updated_at.is_some());
    assert_eq!(
        w.stages.update(&acme, &p, &qa.id, rename("dev")).await,
        Err(StageError::Conflict(
            "a stage with this name already exists"
        ))
    );
}

#[tokio::test]
async fn req_stage_004_reorder_takes_every_active_stage_exactly_once() {
    let w = world();
    let acme = context(ACME, "acme");
    let p = project(&w, "shop", None).await;
    let ids: Vec<String> = list(&w, &p, false)
        .await
        .into_iter()
        .map(|s| s.id)
        .collect();
    let order = vec![ids[2].clone(), ids[0].clone(), ids[1].clone()];
    let done = w.stages.reorder(&acme, &p, order).await.expect("reorder");
    assert_eq!(names(&done), ["prod", "dev", "qa"]);
    assert_eq!(names(&list(&w, &p, false).await), ["prod", "dev", "qa"]);
    for bad in [
        vec![ids[0].clone(), ids[1].clone()],
        vec![
            ids[0].clone(),
            ids[0].clone(),
            ids[1].clone(),
            ids[2].clone(),
        ],
        vec![
            ids[0].clone(),
            ids[1].clone(),
            "00000000-0000-4000-8000-0000000000ff".to_owned(),
        ],
    ] {
        assert!(matches!(
            w.stages.reorder(&acme, &p, bad).await,
            Err(StageError::Invalid(_))
        ));
    }
    assert_eq!(names(&list(&w, &p, false).await), ["prod", "dev", "qa"]);
    // A stage of another project is not accepted either.
    let q = project(&w, "billing", None).await;
    let foreign = list(&w, &q, false).await[0].id.clone();
    let mixed = vec![ids[0].clone(), ids[1].clone(), foreign];
    assert!(matches!(
        w.stages.reorder(&acme, &p, mixed).await,
        Err(StageError::Invalid(_))
    ));
}

#[tokio::test]
async fn req_stage_005_exactly_one_stage_carries_the_flag() {
    let w = world();
    let acme = context(ACME, "acme");
    let p = project(&w, "shop", None).await;
    let items = list(&w, &p, false).await;
    let flag = |id: &str| {
        let id = id.to_owned();
        let (w, acme, p) = (&w, &acme, &p);
        async move {
            w.stages
                .update(
                    acme,
                    p,
                    &id,
                    StageChange {
                        release_of_record: Some(true),
                        ..Default::default()
                    },
                )
                .await
        }
    };
    let moved = flag(&items[1].id).await.expect("move");
    assert!(moved.release_of_record);
    assert_eq!(flagged(&list(&w, &p, false).await), ["qa"]);
    // Setting it again changes nothing.
    flag(&items[1].id).await.expect("again");
    assert_eq!(flagged(&list(&w, &p, false).await), ["qa"]);
    let off = StageChange {
        release_of_record: Some(false),
        ..Default::default()
    };
    assert!(matches!(
        w.stages.update(&acme, &p, &items[1].id, off).await,
        Err(StageError::Invalid(_))
    ));
    assert!(matches!(
        w.stages
            .update(&acme, &p, &items[1].id, StageChange::default())
            .await,
        Err(StageError::Invalid(_))
    ));
}

#[tokio::test]
async fn req_stage_006_the_flagged_stage_cannot_be_archived_until_the_flag_moves() {
    let w = world();
    let acme = context(ACME, "acme");
    let p = project(&w, "shop", None).await;
    let items = list(&w, &p, false).await;
    let archive = |id: &str| {
        let id = id.to_owned();
        let (w, acme, p) = (&w, &acme, &p);
        async move {
            w.stages
                .update(
                    acme,
                    p,
                    &id,
                    StageChange {
                        archived: Some(true),
                        ..Default::default()
                    },
                )
                .await
        }
    };
    assert_eq!(
        archive(&items[2].id).await,
        Err(StageError::Conflict(
            "move the release-of-record flag to another stage first"
        ))
    );
    let both = StageChange {
        archived: Some(true),
        release_of_record: Some(true),
        ..Default::default()
    };
    assert!(matches!(
        w.stages.update(&acme, &p, &items[0].id, both).await,
        Err(StageError::Conflict(_))
    ));
    w.stages
        .update(
            &acme,
            &p,
            &items[1].id,
            StageChange {
                release_of_record: Some(true),
                ..Default::default()
            },
        )
        .await
        .expect("move");
    assert!(archive(&items[2].id).await.expect("archive").archived);
}

#[tokio::test]
async fn req_stage_007_archived_stages_leave_the_list_but_can_be_asked_for() {
    let w = world();
    let acme = context(ACME, "acme");
    let p = project(&w, "shop", None).await;
    let dev = list(&w, &p, false).await[0].clone();
    w.stages
        .update(
            &acme,
            &p,
            &dev.id,
            StageChange {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await
        .expect("archive");
    assert_eq!(names(&list(&w, &p, false).await), ["qa", "prod"]);
    assert_eq!(names(&list(&w, &p, true).await), ["dev", "qa", "prod"]);
    // An archived stage cannot take the flag, and its name can be reused.
    let flag = StageChange {
        release_of_record: Some(true),
        ..Default::default()
    };
    assert!(matches!(
        w.stages.update(&acme, &p, &dev.id, flag).await,
        Err(StageError::Conflict(_))
    ));
    assert!(w.stages.create(&acme, &p, "dev").await.is_ok());
    // Unarchiving into a taken name is refused.
    let back = StageChange {
        archived: Some(false),
        ..Default::default()
    };
    assert!(matches!(
        w.stages.update(&acme, &p, &dev.id, back).await,
        Err(StageError::Conflict(_))
    ));
}

#[tokio::test]
async fn unknown_foreign_and_malformed_ids_are_not_found() {
    let w = world();
    let p = project(&w, "shop", None).await;
    let stage = list(&w, &p, false).await[0].id.clone();
    let other = context(OTHER, "globex");
    let absent = "00000000-0000-4000-8000-0000000000ff";
    assert_eq!(
        w.stages.list(&other, &p, false).await,
        Err(StageError::NotFound)
    );
    assert_eq!(
        w.stages.create(&other, &p, "x").await,
        Err(StageError::NotFound)
    );
    assert_eq!(
        w.stages.update(&other, &p, &stage, rename("x")).await,
        Err(StageError::NotFound)
    );
    assert_eq!(
        w.stages.reorder(&other, &p, vec![stage.clone()]).await,
        Err(StageError::NotFound)
    );
    let acme = context(ACME, "acme");
    assert_eq!(
        w.stages.list(&acme, absent, false).await,
        Err(StageError::NotFound)
    );
    assert_eq!(
        w.stages.list(&acme, "nope", false).await,
        Err(StageError::NotFound)
    );
    assert_eq!(
        w.stages.update(&acme, &p, absent, rename("x")).await,
        Err(StageError::NotFound)
    );
    assert_eq!(
        w.stages.update(&acme, &p, "nope", rename("x")).await,
        Err(StageError::NotFound)
    );
}

#[tokio::test]
async fn stage_writes_are_audited_without_the_data() {
    let w = world();
    let acme = context(ACME, "acme");
    let p = project(&w, "shop", None).await;
    let before = w.events.0.lock().expect("lock").len();
    let added = w.stages.create(&acme, &p, "canary").await.expect("create");
    let events = w.events.0.lock().expect("lock");
    assert_eq!(events.len(), before + 1);
    let event = events.last().expect("event");
    assert_eq!(event.resource.as_deref(), Some("stage"));
    assert_eq!(event.resource_id.as_deref(), Some(added.id.as_str()));
    assert_eq!(event.tenant_id.as_deref(), Some(ACME));
}
