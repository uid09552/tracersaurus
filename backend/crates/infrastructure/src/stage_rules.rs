//! Stage rules in Postgres (task T3.3). Tenant-scoped with row-level security
//! (migration `stage_rules`); every call goes through [`db::with_tenant`].
//!
//! The ETag of a service's rules is `services.stage_rules_rev`. A replacement
//! bumps it in one conditional `UPDATE`, which also locks the service row, so
//! two writers holding the same counter cannot both win; the rules are then
//! deleted and inserted in the same transaction.

use std::{future::Future, pin::Pin};

use diesel::{
    dsl::sql,
    prelude::*,
    sql_types::{Bool, Text, Uuid},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::stage_rules::{
    Requirement, RuleInput, RulesState, StageRuleError, StageRuleRepository,
};
use tracersaurus_domain::TenantId;

use crate::{
    db::{self, DbError, Pool, TenantWork},
    projects::stages,
};

diesel::table! {
    services (id) {
        id -> Uuid,
        project_id -> Uuid,
        stage_rules_rev -> BigInt,
    }
}

diesel::table! {
    stage_rules (service_id, stage_id) {
        tenant_id -> Uuid,
        project_id -> Uuid,
        service_id -> Uuid,
        stage_id -> Uuid,
        requirement -> Text,
    }
}

diesel::define_sql_function! {
    /// The tenant of the current transaction (see the tenants migration).
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Stage rules, kept in Postgres.
#[derive(Clone)]
pub struct PgStageRuleRepository {
    pub(crate) pool: Pool,
}

impl PgStageRuleRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

fn error(_: DbError) -> StageRuleError {
    StageRuleError::Unavailable
}

fn requirement(text: &str) -> Requirement {
    Requirement::parse(text).unwrap_or(Requirement::Optional)
}

/// The rules state of a service, or `None` if the tenant has no such service.
async fn state(
    conn: &mut AsyncPgConnection,
    id: &str,
) -> Result<Option<RulesState>, diesel::result::Error> {
    let service: Option<(String, i64)> = services::table
        .filter(
            sql::<Bool>("services.id = as_uuid(")
                .bind::<Text, _>(id.to_owned())
                .sql(")"),
        )
        .select((
            sql::<Text>("services.project_id::text"),
            services::stage_rules_rev,
        ))
        .first(conn)
        .await
        .optional()?;
    let Some((project, rev)) = service else {
        return Ok(None);
    };
    let active: Vec<String> = stages::table
        .filter(
            sql::<Bool>("stages.project_id = as_uuid(")
                .bind::<Text, _>(project)
                .sql(")"),
        )
        .filter(stages::archived.eq(false))
        .order(sql::<Text>("stages.position, stages.id"))
        .select(sql::<Text>("stages.id::text"))
        .load(conn)
        .await?;
    let stored: Vec<(String, String)> = stage_rules::table
        .filter(
            sql::<Bool>("stage_rules.service_id = as_uuid(")
                .bind::<Text, _>(id.to_owned())
                .sql(")"),
        )
        .select((
            sql::<Text>("stage_rules.stage_id::text"),
            stage_rules::requirement,
        ))
        .load(conn)
        .await?;
    Ok(Some(RulesState {
        stages: active,
        stored: stored
            .into_iter()
            .map(|(stage_id, text)| RuleInput {
                stage_id,
                requirement: requirement(&text),
            })
            .collect(),
        rev,
    }))
}

enum Outcome {
    Done(RulesState),
    Stale,
    Missing,
}

impl StageRuleRepository for PgStageRuleRepository {
    fn load<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
    ) -> Fut<'a, Result<Option<RulesState>, StageRuleError>> {
        Box::pin(async move {
            let id = service_id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { state(conn, &id).await }.boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn replace<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        expected_rev: i64,
        items: Vec<RuleInput>,
    ) -> Fut<'a, Result<RulesState, StageRuleError>> {
        Box::pin(async move {
            let id = service_id.to_owned();
            let outcome = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    // Compare and bump in one statement; it also locks the row.
                    let bumped: Option<String> = diesel::update(
                        services::table
                            .filter(
                                sql::<Bool>("services.id = as_uuid(")
                                    .bind::<Text, _>(&id)
                                    .sql(")"),
                            )
                            .filter(services::stage_rules_rev.eq(expected_rev)),
                    )
                    .set(services::stage_rules_rev.eq(services::stage_rules_rev + 1))
                    .returning(sql::<Text>("services.project_id::text"))
                    .get_result(conn)
                    .await
                    .optional()?;
                    let Some(project) = bumped else {
                        let known = state(conn, &id).await?.is_some();
                        return Ok(if known {
                            Outcome::Stale
                        } else {
                            Outcome::Missing
                        });
                    };
                    diesel::delete(
                        stage_rules::table.filter(
                            sql::<Bool>("stage_rules.service_id = as_uuid(")
                                .bind::<Text, _>(&id)
                                .sql(")"),
                        ),
                    )
                    .execute(conn)
                    .await?;
                    for item in &items {
                        diesel::insert_into(stage_rules::table)
                            .values((
                                stage_rules::tenant_id.eq(current_tenant_id()),
                                stage_rules::project_id.eq(sql::<Uuid>("CAST(")
                                    .bind::<Text, _>(&project)
                                    .sql(" AS uuid)")),
                                stage_rules::service_id
                                    .eq(sql::<Uuid>("CAST(").bind::<Text, _>(&id).sql(" AS uuid)")),
                                stage_rules::stage_id.eq(sql::<Uuid>("CAST(")
                                    .bind::<Text, _>(&item.stage_id)
                                    .sql(" AS uuid)")),
                                stage_rules::requirement.eq(item.requirement.as_str()),
                            ))
                            .execute(conn)
                            .await?;
                    }
                    Ok(match state(conn, &id).await? {
                        Some(state) => Outcome::Done(state),
                        None => Outcome::Missing,
                    })
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            match outcome {
                Outcome::Done(state) => Ok(state),
                Outcome::Stale => Err(StageRuleError::PreconditionFailed),
                Outcome::Missing => Err(StageRuleError::NotFound),
            }
        })
    }
}
