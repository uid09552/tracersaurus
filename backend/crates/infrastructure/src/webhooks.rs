//! Webhooks and their deliveries in Postgres (ADR 0028). Tenant-scoped with
//! row-level security (migration `webhooks`); every call goes through
//! [`db::with_tenant`].
//!
//! [`store_deliveries`] runs inside the transaction that records a stage event,
//! for both write paths, so a delivery exists exactly when its event does. A
//! job holds the delivery ID only (ADR 0006): the address stays in `webhooks`.

use std::{future::Future, pin::Pin, time::SystemTime};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{Array, BigInt, Bool, Integer, Nullable, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    projects::{Actor, ActorKind},
    webhooks::{
        DELIVERY_ATTEMPTS_MAX, DeliveryItem, DeliveryState, WAITING_DELIVERIES_MAX,
        WEBHOOKS_PER_PROJECT_MAX, WebhookChange, WebhookError, WebhookItem, WebhookRecord,
        WebhookRepository,
    },
};
use tracersaurus_domain::{DeliveryFailure, EventKind, TenantId, WebhookEventType, unix_micros};

use crate::{
    db::{self, DbError, Pool, TenantWork},
    sqltime::{from_micros, micros},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The columns of a webhook. The address is not among them.
const WEBHOOK: &str = "w.id::text AS id, w.project_id::text AS project_id, w.name AS name, \
    w.host AS host, w.events AS events, w.active AS active, \
    (extract(epoch from w.paused_at) * 1000000)::bigint AS paused_at, \
    (extract(epoch from w.created_at) * 1000000)::bigint AS created_at, \
    w.created_by_kind AS created_by_kind, w.created_by_id AS created_by_id, \
    w.created_by_name AS created_by_name, \
    (extract(epoch from w.updated_at) * 1000000)::bigint AS updated_at";

/// Microseconds since the epoch, as bound parameter `$n`, to `timestamptz`.
fn at(parameter: u8) -> String {
    format!("(TIMESTAMPTZ 'epoch' + ${parameter}::bigint * INTERVAL '1 microsecond')")
}

#[derive(QueryableByName)]
struct WebhookRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Text)]
    host: String,
    #[diesel(sql_type = Array<Text>)]
    events: Vec<String>,
    #[diesel(sql_type = Bool)]
    active: bool,
    #[diesel(sql_type = Nullable<BigInt>)]
    paused_at: Option<i64>,
    #[diesel(sql_type = BigInt)]
    created_at: i64,
    #[diesel(sql_type = Text)]
    created_by_kind: String,
    #[diesel(sql_type = Text)]
    created_by_id: String,
    #[diesel(sql_type = Text)]
    created_by_name: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    updated_at: Option<i64>,
}

impl WebhookRow {
    fn item(self) -> WebhookItem {
        WebhookItem {
            id: self.id,
            project_id: self.project_id,
            name: self.name,
            host: self.host,
            events: self
                .events
                .iter()
                .filter_map(|e| WebhookEventType::parse(e))
                .collect(),
            active: self.active,
            paused_at: self.paused_at.map(from_micros),
            created_at: from_micros(self.created_at),
            created_by: Actor {
                kind: if self.created_by_kind == "apiKey" {
                    ActorKind::ApiKey
                } else {
                    ActorKind::User
                },
                id: self.created_by_id,
                display_name: self.created_by_name,
            },
            updated_at: self.updated_at.map(from_micros),
        }
    }
}

#[derive(QueryableByName)]
struct DeliveryRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    event_type: String,
    #[diesel(sql_type = Text)]
    stage_event_id: String,
    #[diesel(sql_type = Text)]
    state: String,
    #[diesel(sql_type = Integer)]
    attempts: i32,
    #[diesel(sql_type = Nullable<Integer>)]
    last_status_code: Option<i32>,
    #[diesel(sql_type = Nullable<Text>)]
    last_error: Option<String>,
    #[diesel(sql_type = BigInt)]
    created_at: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    finished_at: Option<i64>,
}

impl DeliveryRow {
    /// The columns are constrained to the known words; a row that is not is
    /// left out rather than shown as something else.
    fn item(self) -> Option<DeliveryItem> {
        Some(DeliveryItem {
            id: self.id,
            event_type: WebhookEventType::parse(&self.event_type)?,
            stage_event_id: self.stage_event_id,
            state: DeliveryState::parse(&self.state)?,
            attempts: u32::try_from(self.attempts).unwrap_or_default(),
            last_status_code: self.last_status_code.and_then(|c| u16::try_from(c).ok()),
            last_error: self.last_error.as_deref().and_then(DeliveryFailure::parse),
            created_at: from_micros(self.created_at),
            finished_at: self.finished_at.map(from_micros),
        })
    }
}

#[derive(QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    flag: bool,
}

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = Text)]
    id: String,
}

#[derive(QueryableByName)]
struct Total {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

fn error(error: DbError) -> WebhookError {
    match error {
        DbError::Conflict => WebhookError::NameTaken,
        _ => WebhookError::Unavailable,
    }
}

fn event_names(events: &[WebhookEventType]) -> Vec<String> {
    events.iter().map(|e| e.as_str().to_owned()).collect()
}

/// `None` for an ID that is no webhook of the tenant.
async fn fetch(
    conn: &mut AsyncPgConnection,
    id: String,
    lock: bool,
) -> Result<Option<WebhookItem>, diesel::result::Error> {
    let suffix = if lock { " FOR UPDATE" } else { "" };
    let rows: Vec<WebhookRow> = sql_query(format!(
        "SELECT {WEBHOOK} FROM webhooks w WHERE w.id = as_uuid($1){suffix}"
    ))
    .bind::<Text, _>(id)
    .load(conn)
    .await?;
    Ok(rows.into_iter().next().map(WebhookRow::item))
}

/// Stores one delivery of the event `event_id` for every active webhook of the
/// project that wants its type, each with its job; one that has
/// [`WAITING_DELIVERIES_MAX`] waiting gets a failed delivery and no job. The
/// webhooks stay locked until the transaction ends, so the count holds.
pub(crate) async fn store_deliveries(
    conn: &mut AsyncPgConnection,
    project_id: &str,
    event_id: &str,
    kind: EventKind,
    superseded: Option<&str>,
    recorded_at: SystemTime,
) -> Result<(), diesel::result::Error> {
    let superseded = match superseded {
        Some(id) => {
            #[derive(QueryableByName)]
            struct Kind {
                #[diesel(sql_type = Text)]
                kind: String,
            }
            let row: Kind = sql_query("SELECT kind FROM stage_events WHERE id = $1::uuid")
                .bind::<Text, _>(id.to_owned())
                .get_result(conn)
                .await?;
            EventKind::parse(&row.kind)
        }
        None => None,
    };
    let Some(event_type) = WebhookEventType::of(kind, superseded) else {
        return Ok(());
    };
    let wanting: Vec<Id> = sql_query(
        "SELECT id::text AS id FROM webhooks \
         WHERE project_id = $1::uuid AND active AND $2 = ANY(events) \
         ORDER BY id FOR NO KEY UPDATE",
    )
    .bind::<Text, _>(project_id.to_owned())
    .bind::<Text, _>(event_type.as_str().to_owned())
    .load(conn)
    .await?;
    let most = i64::try_from(WAITING_DELIVERIES_MAX).unwrap_or(i64::MAX);
    for webhook in wanting {
        let waiting: Total = sql_query(
            "SELECT count(*) AS n FROM (SELECT 1 FROM webhook_deliveries \
             WHERE webhook_id = $1::uuid AND state = 'waiting' LIMIT $2) AS waiting",
        )
        .bind::<Text, _>(webhook.id.clone())
        .bind::<BigInt, _>(most)
        .get_result(conn)
        .await?;
        let full = waiting.n >= most;
        let delivery: Id = sql_query(format!(
            "INSERT INTO webhook_deliveries (tenant_id, webhook_id, stage_event_id, type, \
               state, last_error, created_at, finished_at) \
             VALUES (current_tenant_id(), $1::uuid, $2::uuid, $3, \
               CASE WHEN $4 THEN 'failed' ELSE 'waiting' END, \
               CASE WHEN $4 THEN $5 END, {at}, CASE WHEN $4 THEN {at} END) \
             RETURNING id::text AS id",
            at = at(6),
        ))
        .bind::<Text, _>(webhook.id)
        .bind::<Text, _>(event_id.to_owned())
        .bind::<Text, _>(event_type.as_str().to_owned())
        .bind::<Bool, _>(full)
        .bind::<Text, _>(DeliveryFailure::QueueFull.as_str().to_owned())
        .bind::<BigInt, _>(micros(recorded_at))
        .get_result(conn)
        .await?;
        if !full {
            sql_query(
                "INSERT INTO jobs (tenant_id, kind, payload, max_attempts) \
                 VALUES (current_tenant_id(), 'deliver_webhook', \
                   jsonb_build_object('deliveryId', $1::text), $2)",
            )
            .bind::<Text, _>(delivery.id)
            .bind::<Integer, _>(DELIVERY_ATTEMPTS_MAX)
            .execute(conn)
            .await?;
        }
    }
    Ok(())
}

/// Webhooks, kept in Postgres.
#[derive(Clone)]
pub struct PgWebhookRepository {
    pub(crate) pool: Pool,
}

impl PgWebhookRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

impl WebhookRepository for PgWebhookRepository {
    fn project_archived<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
    ) -> Fut<'a, Result<Option<bool>, WebhookError>> {
        Box::pin(async move {
            let project = project_id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let rows: Vec<Flag> =
                        sql_query("SELECT archived AS flag FROM projects WHERE id = as_uuid($1)")
                            .bind::<Text, _>(project)
                            .load(conn)
                            .await?;
                    Ok(rows.first().map(|r| r.flag))
                }
                .boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: WebhookRecord,
    ) -> Fut<'a, Result<WebhookItem, WebhookError>> {
        Box::pin(async move {
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    // The lock makes counting and inserting one step.
                    let project: Vec<Id> = sql_query(
                        "SELECT id::text AS id FROM projects WHERE id = as_uuid($1) \
                         FOR NO KEY UPDATE",
                    )
                    .bind::<Text, _>(record.project_id.clone())
                    .load(conn)
                    .await?;
                    if project.is_empty() {
                        return Ok(Err(WebhookError::NotFound));
                    }
                    let held: Total =
                        sql_query("SELECT count(*) AS n FROM webhooks WHERE project_id = $1::uuid")
                            .bind::<Text, _>(record.project_id.clone())
                            .get_result(conn)
                            .await?;
                    if usize::try_from(held.n).unwrap_or(usize::MAX) >= WEBHOOKS_PER_PROJECT_MAX {
                        return Ok(Err(WebhookError::TooMany));
                    }
                    let made: Id = sql_query(format!(
                        "INSERT INTO webhooks (tenant_id, project_id, name, url, host, events, \
                           active, url_changed_at, created_at, created_by_kind, created_by_id, \
                           created_by_name) \
                         VALUES (current_tenant_id(), $1::uuid, $2, $3, $4, $5, $6, {at}, {at}, \
                           $8, $9, $10) \
                         RETURNING id::text AS id",
                        at = at(7),
                    ))
                    .bind::<Text, _>(record.project_id)
                    .bind::<Text, _>(record.name)
                    .bind::<Text, _>(record.address.url().to_owned())
                    .bind::<Text, _>(record.address.host_and_port())
                    .bind::<Array<Text>, _>(event_names(&record.events))
                    .bind::<Bool, _>(record.active)
                    .bind::<BigInt, _>(micros(record.at))
                    .bind::<Text, _>(record.actor.kind.as_str().to_owned())
                    .bind::<Text, _>(record.actor.id)
                    .bind::<Text, _>(record.actor.display_name)
                    .get_result(conn)
                    .await?;
                    Ok(fetch(conn, made.id, false)
                        .await?
                        .ok_or(WebhookError::Unavailable))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<WebhookItem>, WebhookError>> {
        Box::pin(async move {
            let id = id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { fetch(conn, id, false).await }.boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<WebhookItem>, WebhookError>> {
        Box::pin(async move {
            let project = project_id.to_owned();
            let (name, id) = after.unzip();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let found: Vec<Id> =
                        sql_query("SELECT id::text AS id FROM projects WHERE id = as_uuid($1)")
                            .bind::<Text, _>(project.clone())
                            .load(conn)
                            .await?;
                    if found.is_empty() {
                        return Ok(Err(WebhookError::NotFound));
                    }
                    let rows: Vec<WebhookRow> = sql_query(format!(
                        "SELECT {WEBHOOK} FROM webhooks w WHERE w.project_id = $1::uuid \
                           AND ($2::text IS NULL OR (w.name, w.id::text) > ($2, $3)) \
                         ORDER BY w.name, w.id::text LIMIT $4"
                    ))
                    .bind::<Text, _>(project)
                    .bind::<Nullable<Text>, _>(name)
                    .bind::<Nullable<Text>, _>(id)
                    .bind::<BigInt, _>(i64::from(limit) + 1)
                    .load(conn)
                    .await?;
                    Ok(Ok(rows.into_iter().map(WebhookRow::item).collect()))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: WebhookChange,
    ) -> Fut<'a, Result<WebhookItem, WebhookError>> {
        Box::pin(async move {
            let (id, expected) = (id.to_owned(), expected_etag.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let Some(current) = fetch(conn, id.clone(), true).await? else {
                        return Ok(Err(WebhookError::NotFound));
                    };
                    if current.etag() != expected {
                        return Ok(Err(WebhookError::PreconditionFailed));
                    }
                    // The ETag must move even when two changes share a clock reading.
                    let before = unix_micros(current.updated_at.unwrap_or(current.created_at));
                    let now = micros(change.at)
                        .max(i64::try_from(before).unwrap_or(i64::MAX).saturating_add(1));
                    let (url, host) = change
                        .address
                        .map(|a| (a.url().to_owned(), a.host_and_port()))
                        .unzip();
                    sql_query(format!(
                        "UPDATE webhooks SET name = coalesce($2, name), url = coalesce($3, url), \
                           host = coalesce($4, host), \
                           url_changed_at = CASE WHEN $3 IS NOT NULL AND $3 <> url THEN {at} \
                             ELSE url_changed_at END, \
                           events = coalesce($5, events), active = coalesce($6, active), \
                           paused_at = CASE WHEN $6 THEN NULL ELSE paused_at END, \
                           failures_in_a_row = CASE WHEN $6 THEN 0 ELSE failures_in_a_row END, \
                           updated_at = {at} \
                         WHERE id = $1::uuid",
                        at = at(7),
                    ))
                    .bind::<Text, _>(id.clone())
                    .bind::<Nullable<Text>, _>(change.name)
                    .bind::<Nullable<Text>, _>(url)
                    .bind::<Nullable<Text>, _>(host)
                    .bind::<Nullable<Array<Text>>, _>(change.events.as_deref().map(event_names))
                    .bind::<Nullable<Bool>, _>(change.active)
                    .bind::<BigInt, _>(now)
                    .execute(conn)
                    .await?;
                    Ok(fetch(conn, id, false)
                        .await?
                        .ok_or(WebhookError::Unavailable))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn delete<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<(), WebhookError>> {
        Box::pin(async move {
            let id = id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    if fetch(conn, id.clone(), true).await?.is_none() {
                        return Ok(Err(WebhookError::NotFound));
                    }
                    sql_query(
                        "DELETE FROM jobs j USING webhook_deliveries d \
                         WHERE d.webhook_id = $1::uuid AND j.kind = 'deliver_webhook' \
                           AND j.payload ->> 'deliveryId' = d.id::text",
                    )
                    .bind::<Text, _>(id.clone())
                    .execute(conn)
                    .await?;
                    // The deliveries go with it (cascade).
                    sql_query("DELETE FROM webhooks WHERE id = $1::uuid")
                        .bind::<Text, _>(id)
                        .execute(conn)
                        .await?;
                    Ok(Ok(()))
                }
                .boxed()
            })
            .await
            .map_err(error)?
        })
    }

    fn deliveries<'a>(
        &'a self,
        tenant: &'a TenantId,
        webhook_id: &'a str,
        since: SystemTime,
        after: Option<(u64, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<DeliveryItem>, WebhookError>> {
        Box::pin(async move {
            let webhook = webhook_id.to_owned();
            let (before, id) = after
                .map(|(at, id)| (i64::try_from(at).unwrap_or(i64::MAX), id))
                .unzip();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let rows: Vec<DeliveryRow> = sql_query(format!(
                        "SELECT d.id::text AS id, d.type AS event_type, \
                           d.stage_event_id::text AS stage_event_id, d.state AS state, \
                           d.attempts AS attempts, d.last_status_code AS last_status_code, \
                           d.last_error AS last_error, \
                           (extract(epoch from d.created_at) * 1000000)::bigint AS created_at, \
                           (extract(epoch from d.finished_at) * 1000000)::bigint AS finished_at \
                         FROM webhook_deliveries d \
                         WHERE d.webhook_id = as_uuid($1) AND d.created_at >= {since} \
                           AND ($3::bigint IS NULL OR d.created_at < {before} \
                                OR (d.created_at = {before} AND d.id > as_uuid($4))) \
                         ORDER BY d.created_at DESC, d.id LIMIT $5",
                        since = at(2),
                        before = at(3),
                    ))
                    .bind::<Text, _>(webhook)
                    .bind::<BigInt, _>(micros(since))
                    .bind::<Nullable<BigInt>, _>(before)
                    .bind::<Nullable<Text>, _>(id)
                    .bind::<BigInt, _>(i64::from(limit) + 1)
                    .load(conn)
                    .await?;
                    Ok(rows.into_iter().filter_map(DeliveryRow::item).collect())
                }
                .boxed()
            })
            .await
            .map_err(error)
        })
    }
}
