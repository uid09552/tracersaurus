//! Release trains against a real Postgres, as the application role (tasks T4.9,
//! T4.10, T5.4; REQ-TRN-001 to 012): storage and the ETag, one version per
//! service under concurrent writers, same-project members, milestone
//! compare-and-set, the timeline and tenant isolation by row-level security.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    stage_events::{NewStageEvent, StageEventRepository, StageEvents},
    tenants::{NewTenant, TenantRepository},
    trains::{
        MemberOutcome, TimelineQuery, TrainError, TrainPatch, TrainPut, TrainQuery, TrainSort,
        Trains, windows,
    },
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{EventKind, Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgServiceRepository, PgStageEventRepository, PgTenantRepository,
    PgTrainRepository, PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    pool: db::Pool,
    trains: Trains,
    events: StageEvents,
    acme: AuthContext,
    globex: AuthContext,
    project: String,
    /// orders 1.0.0, orders 2.0.0, cart 1.0.0, and billing 1.0.0 of another project
    versions: [String; 4],
    stage: String,
}

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

fn context(tenant: TenantId, name: &str) -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: tenant,
        tenant: TenantName::new(name)?,
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    })
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 8,
        connect_timeout: Duration::from_secs(2),
    })?;
    let tenants = PgTenantRepository::new(pool.clone());
    let mut ids = Vec::new();
    for name in ["acme", "globex"] {
        let created = tenants
            .create(&NewTenant {
                name: TenantName::new(name)?,
                display_name: None,
            })
            .await
            .map_err(|e| format!("{e:?}"))?;
        ids.push(created.id);
    }
    let globex = ids.pop().ok_or("no tenant")?;
    let acme = ids.pop().ok_or("no tenant")?;
    let at = UNIX_EPOCH + Duration::from_micros(1_800_000_000_000_000);
    let projects = PgProjectRepository::new(pool.clone());
    let mut made = Vec::new();
    for name in ["shop", "other"] {
        made.push(
            projects
                .create(
                    &acme,
                    ProjectRecord {
                        name: name.to_owned(),
                        description: None,
                        labels: vec![],
                        stages: vec!["dev".to_owned(), "prod".to_owned()],
                        actor: actor(),
                        at,
                    },
                )
                .await
                .map_err(|e| format!("{e:?}"))?,
        );
    }
    let services = PgServiceRepository::new(pool.clone());
    let versions = PgVersionRepository::new(pool.clone());
    let mut version_ids = Vec::new();
    let mut known: BTreeMap<(usize, &str), String> = BTreeMap::new();
    for (project, service, version) in [
        (0, "orders", "1.0.0"),
        (0, "orders", "2.0.0"),
        (0, "cart", "1.0.0"),
        (1, "billing", "1.0.0"),
    ] {
        let project_id = made[project].project.id.clone();
        let service_id = match known.get(&(project, service)) {
            Some(id) => id.clone(),
            None => {
                let id = services
                    .create(
                        &acme,
                        ServiceRecord {
                            project_id,
                            name: service.to_owned(),
                            description: None,
                            purl: None,
                            tags: BTreeMap::new(),
                            version_rule: None,
                            actor: actor(),
                            at,
                        },
                    )
                    .await
                    .map_err(|e| format!("{e:?}"))?
                    .id;
                known.insert((project, service), id.clone());
                id
            }
        };
        version_ids.push(
            versions
                .create(
                    &acme,
                    VersionRecord {
                        service_id,
                        version: version.to_owned(),
                        sort: sort_key(version),
                        release_notes: None,
                        tags: BTreeMap::new(),
                        actor: actor(),
                        at,
                    },
                )
                .await
                .map_err(|e| format!("{e:?}"))?
                .id,
        );
    }
    let events = Arc::new(PgStageEventRepository::new(pool.clone()));
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_802_217_600)));
    Ok(Fixture {
        trains: Trains::new(
            Arc::new(PgTrainRepository::new(pool.clone())),
            clock.clone(),
            Arc::new(TracingAuditLog),
        ),
        events: StageEvents::new(events, clock, Arc::new(TracingAuditLog)),
        stage: made[0].stages[0].id.clone(),
        project: made[0].project.id.clone(),
        versions: [
            version_ids[0].clone(),
            version_ids[1].clone(),
            version_ids[2].clone(),
            version_ids[3].clone(),
        ],
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        db,
        pool,
    })
}

fn input(start: &str, end: &str) -> TrainPut {
    TrainPut {
        description: None,
        start_date: start.to_owned(),
        end_date: end.to_owned(),
    }
}

fn query() -> TrainQuery {
    TrainQuery {
        q: None,
        from: None,
        to: None,
        include_archived: false,
        sort: TrainSort::StartDate,
        descending: false,
        limit: 50,
        after: None,
    }
}

async fn train(f: &Fixture, name: &str, start: &str, end: &str) -> Result<String, TrainError> {
    Ok(f.trains
        .put(&f.acme, &f.project, name, None, input(start, end))
        .await?
        .0
        .id)
}

#[tokio::test]
async fn trains_are_stored_updated_with_the_etag_and_listed() -> TestResult {
    let f = fixture().await?;
    let (first, created) = f
        .trains
        .put(
            &f.acme,
            &f.project,
            "2027.03",
            None,
            input("2027-02-01", "2027-03-31"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(created);
    let (again, created) = f
        .trains
        .put(
            &f.acme,
            &f.project,
            "2027.03",
            None,
            input("2027-02-01", "2027-03-31"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(!created);
    assert_eq!(again, first);
    let moved = f
        .trains
        .update(
            &f.acme,
            &first.id,
            Some(&first.etag()),
            TrainPatch {
                end_date: Some("2027-04-15".to_owned()),
                description: Some("Spring".to_owned()),
                ..Default::default()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (moved.end_date.as_str(), moved.description.as_deref()),
        ("2027-04-15", Some("Spring"))
    );
    let stale = f
        .trains
        .update(
            &f.acme,
            &first.id,
            Some(&first.etag()),
            TrainPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await
        .err();
    assert_eq!(stale, Some(TrainError::PreconditionFailed));
    train(&f, "2027.02", "2027-01-01", "2027-02-15")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let names: Vec<_> = f
        .trains
        .list(&f.acme, &f.project, query())
        .await
        .map_err(|e| format!("{e:?}"))?
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(names, ["2027.02", "2027.03"]);
    let page = TrainQuery {
        limit: 1,
        ..query()
    };
    let rows = f
        .trains
        .list(&f.acme, &f.project, page.clone())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(rows.len(), 2);
    let next = TrainQuery {
        after: Some((rows[0].start_date.clone(), rows[0].id.clone())),
        ..page
    };
    let rows = f
        .trains
        .list(&f.acme, &f.project, next)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(rows[0].name, "2027.03");
    let search = TrainQuery {
        q: Some("02".to_owned()),
        from: Some("2027-01-10".to_owned()),
        to: Some("2027-01-20".to_owned()),
        ..query()
    };
    assert_eq!(
        f.trains
            .list(&f.acme, &f.project, search)
            .await
            .map_err(|e| format!("{e:?}"))?
            .len(),
        1
    );
    f.db.drop().await
}

#[tokio::test]
async fn a_train_holds_one_version_per_service_even_under_concurrent_writers() -> TestResult {
    let f = fixture().await?;
    let id = train(&f, "t", "2027-02-01", "2027-03-31")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let (a, b) = tokio::join!(
        f.trains.add_member(&f.acme, &id, &f.versions[0]),
        f.trains.add_member(&f.acme, &id, &f.versions[1]),
    );
    let outcomes = [a, b];
    let added = outcomes
        .iter()
        .filter(|r| matches!(r, Ok(MemberOutcome::Added)))
        .count();
    let conflicts = outcomes
        .iter()
        .filter(|r| matches!(r, Err(TrainError::Conflict(_))))
        .count();
    assert_eq!((added, conflicts), (1, 1), "{outcomes:?}");
    assert_eq!(
        f.trains
            .add_member(&f.acme, &id, &f.versions[2])
            .await
            .map_err(|e| format!("{e:?}"))?,
        MemberOutcome::Added
    );
    let ids = f
        .trains
        .member_ids(&f.acme, &id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(ids.len(), 2);
    assert_eq!(ids[0], f.versions[2], "cart comes before orders");
    f.db.drop().await
}

#[tokio::test]
async fn members_must_belong_to_the_trains_project_and_to_an_open_train() -> TestResult {
    let f = fixture().await?;
    let id = train(&f, "t", "2027-02-01", "2027-03-31")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let error = f
        .trains
        .add_member(&f.acme, &id, &f.versions[3])
        .await
        .err();
    assert!(matches!(error, Some(TrainError::Invalid(_))), "{error:?}");
    // The database refuses it too, even for the table owner: the foreign keys carry the project.
    let mut owner = f.db.owner().await?;
    let raw = sql_query(format!(
        "INSERT INTO train_members (tenant_id, project_id, train_id, service_id, \
           service_version_id, added_by_kind, added_by_id, added_by_name) \
         SELECT t.tenant_id, t.project_id, t.id, v.service_id, v.id, 'user', 'u', 'u' \
         FROM release_trains t, service_versions v WHERE t.id = '{id}' AND v.id = '{}'",
        f.versions[3]
    ))
    .execute(&mut owner)
    .await;
    assert!(
        raw.is_err(),
        "a member of another project must violate a foreign key"
    );
    f.trains
        .add_member(&f.acme, &id, &f.versions[0])
        .await
        .map_err(|e| format!("{e:?}"))?;
    let trains = f
        .trains
        .version_trains(&f.acme, &f.versions[0])
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(trains.len(), 1);
    f.trains
        .remove_member(&f.acme, &id, &f.versions[0])
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        f.trains
            .remove_member(&f.acme, &id, &f.versions[0])
            .await
            .err(),
        Some(TrainError::NotFound)
    );
    let train = f
        .trains
        .get(&f.acme, &id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.trains
        .update(
            &f.acme,
            &id,
            Some(&train.etag()),
            TrainPatch {
                archived: Some(true),
                ..Default::default()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        f.trains
            .add_member(&f.acme, &id, &f.versions[0])
            .await
            .err(),
        Some(TrainError::Archived)
    );
    f.db.drop().await
}

#[tokio::test]
async fn milestones_are_put_by_name_and_reached_once_per_state() -> TestResult {
    let f = fixture().await?;
    let id = train(&f, "t", "2027-02-01", "2027-03-31")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let (made, created) = f
        .trains
        .put_milestone(
            &f.acme,
            &id,
            "Code freeze",
            Some("code-freeze".to_owned()),
            "2027-03-01".to_owned(),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(created);
    let (moved, created) = f
        .trains
        .put_milestone(
            &f.acme,
            &id,
            "Code freeze",
            Some("code-freeze".to_owned()),
            "2027-03-02".to_owned(),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(!created);
    assert_eq!(
        (moved.id.as_str(), moved.planned_date.as_str()),
        (made.id.as_str(), "2027-03-02")
    );
    let reached = f
        .trains
        .reached(
            &f.acme,
            &id,
            "Code freeze",
            Some("2027-03-02T12:00:00.123456Z"),
            None,
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        reached.reached_at,
        Some(UNIX_EPOCH + Duration::from_micros(1_803_988_800_123_456))
    );
    let reason = f
        .trains
        .reached(
            &f.acme,
            &id,
            "Code freeze",
            Some("2027-03-03T12:00:00Z"),
            None,
        )
        .await
        .err();
    assert!(matches!(reason, Some(TrainError::Invalid(_))));
    f.trains
        .reached(
            &f.acme,
            &id,
            "Code freeze",
            Some("2027-03-03T12:00:00Z"),
            Some("wrong day"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let all = f
        .trains
        .milestones(&f.acme, &id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(all.len(), 1);
    f.trains
        .delete_milestone(&f.acme, &id, "Code freeze")
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        f.trains
            .delete_milestone(&f.acme, &id, "Code freeze")
            .await
            .err(),
        Some(TrainError::NotFound)
    );
    f.db.drop().await
}

#[tokio::test]
async fn the_timeline_reads_trains_milestones_and_stage_windows() -> TestResult {
    let f = fixture().await?;
    let id = train(&f, "t", "2027-02-01", "2027-03-31")
        .await
        .map_err(|e| format!("{e:?}"))?;
    train(&f, "later", "2027-09-01", "2027-09-30")
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.trains
        .add_member(&f.acme, &id, &f.versions[0])
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.trains
        .add_member(&f.acme, &id, &f.versions[2])
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.trains
        .put_milestone(&f.acme, &id, "Code freeze", None, "2027-03-01".to_owned())
        .await
        .map_err(|e| format!("{e:?}"))?;
    for (n, (version, date)) in [
        (&f.versions[0], "2027-02-08"),
        (&f.versions[2], "2027-02-15"),
    ]
    .into_iter()
    .enumerate()
    {
        f.events
            .record(
                &f.acme,
                version,
                Some(&format!("key-0000000{n}")),
                NewStageEvent {
                    stage_id: f.stage.clone(),
                    kind: EventKind::Planned,
                    planned_date: Some(date.to_owned()),
                    actual_at: None,
                    reason: None,
                    supersedes: None,
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    let range = |from: &str, to: &str| TimelineQuery {
        from: from.to_owned(),
        to: to.to_owned(),
        project_id: None,
        train_id: None,
        service_id: None,
        include_archived: false,
        limit: 0,
    };
    let timeline = f
        .trains
        .timeline(&f.acme, range("2027-02-01", "2027-03-31"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(timeline.items.len(), 1);
    let item = &timeline.items[0];
    assert_eq!((item.milestones.len(), item.windows.len()), (1, 1));
    assert_eq!(
        (item.windows[0].from.as_str(), item.windows[0].to.as_str()),
        ("2027-02-08", "2027-02-15")
    );
    let wide = f
        .trains
        .timeline(&f.acme, range("2027-01-01", "2027-12-31"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(wide.items.len(), 2);
    f.db.drop().await
}

/// REQ-SCH-014: archiving a project takes its trains off the calendar.
#[tokio::test]
async fn the_timeline_leaves_out_trains_of_archived_projects() -> TestResult {
    let f = fixture().await?;
    train(&f, "t", "2027-02-01", "2027-03-31")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let range = TimelineQuery {
        from: "2027-02-01".to_owned(),
        to: "2027-03-31".to_owned(),
        project_id: None,
        train_id: None,
        service_id: None,
        include_archived: false,
        limit: 0,
    };
    let count = async |query: TimelineQuery| {
        f.trains
            .timeline(&f.acme, query)
            .await
            .map(|t| t.items.len())
            .map_err(|e| format!("{e:?}"))
    };
    assert_eq!(count(range.clone()).await?, 1);

    let id = f.project.clone();
    db::with_tenant(&f.pool, &f.acme.tenant_id, move |conn| {
        Box::pin(async move {
            sql_query("UPDATE projects SET archived = true WHERE id = $1::uuid")
                .bind::<diesel::sql_types::Text, _>(id)
                .execute(conn)
                .await
        })
    })
    .await
    .map_err(|e| format!("{e:?}"))?;

    assert_eq!(count(range.clone()).await?, 0);
    // Not even when archived versions and trains are asked for.
    let with_archived = TimelineQuery {
        include_archived: true,
        project_id: Some(f.project.clone()),
        ..range
    };
    assert_eq!(count(with_archived).await?, 0);
    f.db.drop().await
}

#[tokio::test]
async fn another_tenant_sees_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    let id = train(&f, "t", "2027-02-01", "2027-03-31")
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.trains
        .add_member(&f.acme, &id, &f.versions[0])
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.trains
        .put_milestone(&f.acme, &id, "m", None, "2027-02-05".to_owned())
        .await
        .map_err(|e| format!("{e:?}"))?;
    let g = &f.globex;
    assert_eq!(f.trains.get(g, &id).await.err(), Some(TrainError::NotFound));
    assert_eq!(
        f.trains.member_ids(g, &id).await.err(),
        Some(TrainError::NotFound)
    );
    assert_eq!(
        f.trains.milestones(g, &id).await.err(),
        Some(TrainError::NotFound)
    );
    assert_eq!(
        f.trains.add_member(g, &id, &f.versions[2]).await.err(),
        Some(TrainError::NotFound)
    );
    assert_eq!(
        f.trains.reached(g, &id, "m", None, None).await.err(),
        Some(TrainError::NotFound)
    );
    assert_eq!(
        f.trains.version_trains(g, &f.versions[0]).await.err(),
        Some(TrainError::NotFound)
    );
    assert_eq!(
        f.trains.list(g, &f.project, query()).await.err(),
        Some(TrainError::NotFound)
    );
    let own = f
        .trains
        .put(g, &f.project, "t", None, input("2027-02-01", "2027-03-31"))
        .await
        .err();
    assert_eq!(own, Some(TrainError::NotFound));
    let none = f
        .trains
        .timeline(
            g,
            TimelineQuery {
                from: "2027-01-01".to_owned(),
                to: "2027-12-31".to_owned(),
                project_id: None,
                train_id: None,
                service_id: None,
                include_archived: true,
                limit: 0,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(none.items.is_empty());
    // Nothing of acme changed.
    assert_eq!(
        f.trains
            .member_ids(&f.acme, &id)
            .await
            .map_err(|e| format!("{e:?}"))?
            .len(),
        1
    );
    f.db.drop().await
}

/// REQ-TRN-011: the windows the database computes from the current status are
/// those of the stage events, as `windows` derives them one member at a time.
#[tokio::test]
async fn the_stage_windows_match_the_stage_events() -> TestResult {
    let f = fixture().await?;
    let train_id = train(&f, "t", "2027-02-01", "2027-03-31")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let members = [f.versions[0].clone(), f.versions[2].clone()];
    for version in &members {
        f.trains
            .add_member(&f.acme, &train_id, version)
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    let (statuses_of_first, _) = f
        .events
        .status(&f.acme, &members[0])
        .await
        .map_err(|e| format!("{e:?}"))?;
    let [dev, prod] = [0, 1].map(|i| statuses_of_first[i].stage_id.clone());
    // Days before the clock of the fixture (2027-02-10).
    let at = |day: u32| format!("2027-02-{day:02}T12:00:00Z");
    let events = [
        // orders: released on dev (planned before), a plan on prod.
        (0, &dev, EventKind::Planned, Some("2027-02-03"), None),
        (0, &dev, EventKind::Released, None, Some(at(5))),
        (0, &prod, EventKind::Planned, Some("2027-03-01"), None),
        (0, &prod, EventKind::Planned, Some("2027-03-09"), None),
        // cart: released and rolled back on dev, released on prod.
        (1, &dev, EventKind::Released, None, Some(at(1))),
        (1, &dev, EventKind::RolledBack, None, Some(at(2))),
        (1, &prod, EventKind::Released, None, Some(at(9))),
    ];
    for (n, (member, stage, kind, planned, actual)) in events.into_iter().enumerate() {
        f.events
            .record(
                &f.acme,
                &members[member],
                Some(&format!("window-{n:04}")),
                NewStageEvent {
                    stage_id: stage.clone(),
                    kind,
                    planned_date: planned.map(str::to_owned),
                    actual_at: actual.clone(),
                    reason: (kind == EventKind::RolledBack).then(|| "broken".to_owned()),
                    supersedes: None,
                },
            )
            .await
            .map_err(|e| format!("event {n}: {e:?}"))?;
    }
    let range = TimelineQuery {
        from: "2027-02-01".to_owned(),
        to: "2027-03-31".to_owned(),
        project_id: None,
        train_id: None,
        service_id: None,
        include_archived: false,
        limit: 0,
    };
    let repository = PgStageEventRepository::new(f.pool.clone());
    for archive_prod in [false, true] {
        if archive_prod {
            let id = prod.clone();
            db::with_tenant(&f.pool, &f.acme.tenant_id, move |conn| {
                Box::pin(async move {
                    sql_query("UPDATE stages SET archived = true, release_of_record = false WHERE id = $1::uuid")
                        .bind::<diesel::sql_types::Text, _>(id)
                        .execute(conn)
                        .await
                })
            })
            .await
            .map_err(|e| format!("{e:?}"))?;
        }
        let timeline = f
            .trains
            .timeline(&f.acme, range.clone())
            .await
            .map_err(|e| format!("{e:?}"))?;
        let overviews = repository
            .overviews(&f.acme.tenant_id, &members)
            .await
            .map_err(|e| format!("{e:?}"))?;
        let expected = windows(&overviews, &members);
        assert_eq!(expected.len(), if archive_prod { 1 } else { 2 });
        assert_eq!(timeline.items[0].windows, expected, "{archive_prod}");
    }
    f.db.drop().await
}
