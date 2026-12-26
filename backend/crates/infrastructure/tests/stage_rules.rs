//! Stage rules against a real Postgres, as the application role (task T3.3,
//! REQ-SVC-005, REQ-SVC-006): storage, the counter that is the ETag, the
//! same-project guarantee of the schema, and tenant isolation.

mod common;

use std::{
    collections::BTreeMap,
    time::{Duration, UNIX_EPOCH},
};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    stage_rules::{Requirement, RuleInput, StageRuleError, StageRuleRepository},
    stages::{StageChange, StageRepository},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgServiceRepository, PgStageRepository, PgStageRuleRepository,
    PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    rules: PgStageRuleRepository,
    stages: PgStageRepository,
    acme: TenantId,
    globex: TenantId,
    project: String,
    service: String,
    stage: BTreeMap<String, String>,
    foreign_stage: String,
}

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

const AT: u64 = 1_800_000_000_000_000;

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
    let projects = PgProjectRepository::new(pool.clone());
    let stages = PgStageRepository::new(pool.clone());
    let mut made = Vec::new();
    for name in ["shop", "billing"] {
        let created = projects
            .create(
                &acme,
                ProjectRecord {
                    name: name.to_owned(),
                    description: None,
                    labels: vec![],
                    stages: vec!["dev".to_owned(), "qa".to_owned(), "prod".to_owned()],
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(AT),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        made.push(created.project.id);
    }
    let billing = made.pop().ok_or("no project")?;
    let project = made.pop().ok_or("no project")?;
    let list = stages
        .list(&acme, &project, false)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let stage = list.into_iter().map(|s| (s.name, s.id)).collect();
    let foreign_stage = stages
        .list(&acme, &billing, false)
        .await
        .map_err(|e| format!("{e:?}"))?
        .remove(0)
        .id;
    let service = PgServiceRepository::new(pool.clone())
        .create(
            &acme,
            ServiceRecord {
                project_id: project.clone(),
                name: "orders".to_owned(),
                description: None,
                purl: None,
                tags: BTreeMap::new(),
                version_rule: None,
                actor: actor(),
                at: UNIX_EPOCH + Duration::from_micros(AT),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .id;
    Ok(Fixture {
        db,
        rules: PgStageRuleRepository::new(pool),
        stages,
        acme,
        globex,
        project,
        service,
        stage,
        foreign_stage,
    })
}

fn rule(stage: &str, requirement: Requirement) -> RuleInput {
    RuleInput {
        stage_id: stage.to_owned(),
        requirement,
    }
}

#[tokio::test]
async fn a_new_service_has_no_rules_and_the_active_stages_in_order() -> TestResult {
    let f = fixture().await?;
    let state = f
        .rules
        .load(&f.acme, &f.service)
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("missing")?;
    assert_eq!(state.rev, 0);
    assert!(state.stored.is_empty());
    assert_eq!(
        state.stages,
        [
            f.stage["dev"].as_str(),
            f.stage["qa"].as_str(),
            f.stage["prod"].as_str()
        ]
    );
    // an archived stage leaves the list
    let archive = StageChange {
        archived: Some(true),
        ..StageChange::default()
    };
    f.stages
        .update(
            &f.acme,
            &f.project,
            &f.stage["qa"],
            archive,
            UNIX_EPOCH + Duration::from_micros(AT + 1),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let state = f
        .rules
        .load(&f.acme, &f.service)
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("missing")?;
    assert_eq!(
        state.stages,
        [f.stage["dev"].as_str(), f.stage["prod"].as_str()]
    );
    Ok(())
}

#[tokio::test]
async fn rules_are_replaced_as_a_whole_and_the_counter_moves() -> TestResult {
    let f = fixture().await?;
    let first = f
        .rules
        .replace(
            &f.acme,
            &f.service,
            0,
            vec![
                rule(&f.stage["prod"], Requirement::Mandatory),
                rule(&f.stage["dev"], Requirement::Optional),
            ],
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(first.rev, 1);
    assert_eq!(first.stored.len(), 2);
    let second = f
        .rules
        .replace(
            &f.acme,
            &f.service,
            1,
            vec![rule(&f.stage["qa"], Requirement::Mandatory)],
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(second.rev, 2);
    assert_eq!(
        second.stored,
        [rule(&f.stage["qa"], Requirement::Mandatory)]
    );
    // a stale counter changes nothing
    assert_eq!(
        f.rules.replace(&f.acme, &f.service, 1, vec![]).await.err(),
        Some(StageRuleError::PreconditionFailed)
    );
    let now = f
        .rules
        .load(&f.acme, &f.service)
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("missing")?;
    assert_eq!((now.rev, now.stored.len()), (2, 1));
    Ok(())
}

#[tokio::test]
async fn two_writers_with_the_same_counter_cannot_both_win() -> TestResult {
    let f = fixture().await?;
    let mut set = tokio::task::JoinSet::new();
    for stage in ["dev", "qa", "prod", "dev", "qa", "prod"] {
        let (rules, tenant, service) = (f.rules.clone(), f.acme.clone(), f.service.clone());
        let items = vec![rule(&f.stage[stage], Requirement::Mandatory)];
        set.spawn(async move { rules.replace(&tenant, &service, 0, items).await });
    }
    let mut won = 0;
    while let Some(result) = set.join_next().await {
        match result? {
            Ok(_) => won += 1,
            Err(e) => assert_eq!(e, StageRuleError::PreconditionFailed),
        }
    }
    assert_eq!(won, 1);
    let now = f
        .rules
        .load(&f.acme, &f.service)
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("missing")?;
    assert_eq!((now.rev, now.stored.len()), (1, 1));
    Ok(())
}

#[tokio::test]
async fn another_tenant_sees_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    assert_eq!(
        f.rules
            .load(&f.globex, &f.service)
            .await
            .map_err(|e| format!("{e:?}"))?,
        None
    );
    assert_eq!(
        f.rules
            .replace(&f.globex, &f.service, 0, vec![])
            .await
            .err(),
        Some(StageRuleError::NotFound)
    );
    let now = f
        .rules
        .load(&f.acme, &f.service)
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("missing")?;
    assert_eq!(now.rev, 0);
    Ok(())
}

/// The schema keeps a rule inside one project even when the application is bypassed.
#[tokio::test]
async fn the_database_refuses_a_rule_for_another_projects_stage() -> TestResult {
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    let insert = |stage: &str, requirement: &str| {
        format!(
            "INSERT INTO stage_rules (tenant_id, project_id, service_id, stage_id, requirement) \
             SELECT tenant_id, project_id, id, '{stage}'::uuid, '{requirement}' FROM services WHERE id = '{}'::uuid",
            f.service
        )
    };
    assert!(
        sql_query(insert(&f.foreign_stage, "mandatory"))
            .execute(&mut owner)
            .await
            .is_err()
    );
    assert!(
        sql_query(insert(&f.stage["dev"], "required"))
            .execute(&mut owner)
            .await
            .is_err()
    );
    assert!(
        sql_query(insert(&f.stage["dev"], "mandatory"))
            .execute(&mut owner)
            .await
            .is_ok()
    );
    f.db.drop().await?;
    Ok(())
}
