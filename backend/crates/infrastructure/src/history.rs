//! Reads the change history that the database triggers write (ADR 0023).

use std::{future::Future, pin::Pin};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::history::{ChangeItem, ChangeQuery, HistoryError, HistoryRepository};
use tracersaurus_domain::TenantId;

use crate::{
    db::{self, TenantWork},
    sqltime::{from_micros, micros},
};

pub struct PgHistoryRepository {
    pool: db::Pool,
}

impl PgHistoryRepository {
    pub fn new(pool: db::Pool) -> Self {
        Self { pool }
    }
}

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = BigInt)]
    id: i64,
    #[diesel(sql_type = BigInt)]
    at: i64,
    #[diesel(sql_type = Text)]
    actor_kind: String,
    #[diesel(sql_type = Text)]
    actor_id: String,
    #[diesel(sql_type = Text)]
    actor_name: String,
    #[diesel(sql_type = Text)]
    entity: String,
    #[diesel(sql_type = Text)]
    operation: String,
    #[diesel(sql_type = Nullable<Text>)]
    project_id: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    service_id: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    service_version_id: Option<String>,
    #[diesel(sql_type = Text)]
    subject: String,
    #[diesel(sql_type = Text)]
    changes: String,
}

/// `%text%` with the text taken literally.
fn contains(text: &str) -> String {
    let escaped = text
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

/// The columns of a [`Row`]; `$1` to `$9` mean the same in both filters below.
const COLUMNS: &str = "
    SELECT id, (extract(epoch FROM at) * 1000000)::bigint AS at, actor_kind, actor_id, actor_name,
           entity, operation, project_id::text AS project_id, service_id::text AS service_id,
           service_version_id::text AS service_version_id, subject, changes::text AS changes
      FROM change_log
     WHERE tenant_id = current_tenant_id()";

const WITHOUT_TEXT: &str = "
       AND ($1 IS NULL OR id < $1)
       AND ($2 IS NULL OR entity = $2)
       AND ($3 IS NULL OR project_id = $3::uuid)
       AND ($4 IS NULL OR service_id = $4::uuid)
       AND ($5 IS NULL OR service_version_id = $5::uuid)
       AND $6 IS NULL
       AND ($7 IS NULL OR at >= TIMESTAMPTZ 'epoch' + $7 * INTERVAL '1 microsecond')
       AND ($8 IS NULL OR at < TIMESTAMPTZ 'epoch' + $8 * INTERVAL '1 microsecond')
     ORDER BY id DESC
     LIMIT $9";

/// Row-level security keeps `LIKE` from using an index, so a database function
/// finds the IDs (ADR 0025). The entries are read here, under the policy.
const WITH_TEXT: &str = "
       AND id IN (SELECT search_change_log(lower($6), $1, $2, $3::uuid, $4::uuid, $5::uuid,
             TIMESTAMPTZ 'epoch' + $7 * INTERVAL '1 microsecond',
             TIMESTAMPTZ 'epoch' + $8 * INTERVAL '1 microsecond', $9))
     ORDER BY id DESC";

impl HistoryRepository for PgHistoryRepository {
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a ChangeQuery,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<ChangeItem>, HistoryError>> + Send + 'a>> {
        Box::pin(async move {
            let query = query.clone();
            let filter = if query.q.is_some() {
                WITH_TEXT
            } else {
                WITHOUT_TEXT
            };
            let list = format!("{COLUMNS}{filter}");
            let rows: Vec<Row> = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    sql_query(list)
                        .bind::<Nullable<BigInt>, _>(query.before)
                        .bind::<Nullable<Text>, _>(query.entity)
                        .bind::<Nullable<Text>, _>(query.project_id)
                        .bind::<Nullable<Text>, _>(query.service_id)
                        .bind::<Nullable<Text>, _>(query.service_version_id)
                        .bind::<Nullable<Text>, _>(query.q.as_deref().map(contains))
                        .bind::<Nullable<BigInt>, _>(query.from.map(micros))
                        .bind::<Nullable<BigInt>, _>(query.to.map(micros))
                        .bind::<BigInt, _>(i64::from(query.limit) + 1)
                        .load(conn)
                        .await
                }
                .boxed()
            })
            .await
            .map_err(|_| HistoryError::Unavailable)?;
            Ok(rows
                .into_iter()
                .map(|r| ChangeItem {
                    id: r.id,
                    at: from_micros(r.at),
                    actor_kind: r.actor_kind,
                    actor_id: r.actor_id,
                    actor_name: r.actor_name,
                    entity: r.entity,
                    operation: r.operation,
                    project_id: r.project_id,
                    service_id: r.service_id,
                    service_version_id: r.service_version_id,
                    subject: r.subject,
                    changes: serde_json::from_str(&r.changes).unwrap_or_default(),
                })
                .collect())
        })
    }
}
