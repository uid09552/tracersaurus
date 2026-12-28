//! SBOM files and revisions in Postgres (task T7.1). Tenant-scoped with
//! row-level security (migration `sboms`); every call goes through
//! [`db::with_tenant`].
//!
//! An upload is one transaction that first locks the service version's row, so
//! two uploads for one version run one after the other: they end in one file
//! row and one revision per distinct file, and at most one revision is current.

use std::{
    future::Future,
    pin::Pin,
    time::{Duration, UNIX_EPOCH},
};

use diesel::{
    QueryableByName,
    pg::sql_types::Array,
    sql_query,
    sql_types::{BigInt, Binary, Bool, Integer, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{Actor, ActorKind},
    sboms::{
        NewSbom, SbomAfter, SbomContent, SbomError, SbomFailure, SbomFormat, SbomItem,
        SbomRepository, SbomStatus, StoreOutcome,
    },
};
use tracersaurus_domain::TenantId;

use crate::{
    sbom_cyclonedx::parse_cyclonedx,
    sbom_spdx::parse_spdx,
    sbom_worker::{Uploader, write_parsed},
};

use crate::db::{self, DbError, Pool, TenantWork};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// SBOMs, kept in Postgres.
#[derive(Clone)]
pub struct PgSbomRepository {
    pub(crate) pool: Pool,
}

impl PgSbomRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

fn error(_: DbError) -> SbomError {
    SbomError::Unavailable
}

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    service_version_id: String,
    #[diesel(sql_type = Text)]
    format: String,
    #[diesel(sql_type = Nullable<Text>)]
    spec_version: Option<String>,
    #[diesel(sql_type = Text)]
    sha256: String,
    #[diesel(sql_type = BigInt)]
    size_bytes: i64,
    #[diesel(sql_type = Text)]
    status: String,
    #[diesel(sql_type = Nullable<Integer>)]
    component_count: Option<i32>,
    #[diesel(sql_type = Nullable<Text>)]
    error_title: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    error_detail: Option<String>,
    #[diesel(sql_type = Array<Text>)]
    licenses: Vec<String>,
    #[diesel(sql_type = Bool)]
    current: bool,
    #[diesel(sql_type = BigInt)]
    uploaded_micros: i64,
    #[diesel(sql_type = Text)]
    by_kind: String,
    #[diesel(sql_type = Text)]
    by_id: String,
    #[diesel(sql_type = Text)]
    by_name: String,
}

const SELECT_ITEM: &str = "SELECT s.id::text AS id, s.service_version_id::text AS service_version_id, \
     s.format, s.spec_version, encode(s.file_sha256, 'hex') AS sha256, octet_length(f.content)::bigint AS size_bytes, \
     s.status, s.component_count, s.licenses, s.error->>'title' AS error_title, s.error->>'detail' AS error_detail, s.current, \
     (extract(epoch FROM s.uploaded_at) * 1000000)::bigint AS uploaded_micros, \
     s.uploaded_by_kind AS by_kind, s.uploaded_by_id AS by_id, s.uploaded_by_name AS by_name \
     FROM sboms s JOIN sbom_files f ON f.tenant_id = s.tenant_id AND f.sha256 = s.file_sha256";

fn item(row: Row) -> Option<SbomItem> {
    let micros = u64::try_from(row.uploaded_micros).ok()?;
    let error = match (row.error_title, row.error_detail) {
        (Some(title), Some(detail)) => Some(SbomFailure { title, detail }),
        (Some(title), None) => Some(SbomFailure {
            title,
            detail: String::new(),
        }),
        _ => None,
    };
    Some(SbomItem {
        id: row.id,
        service_version_id: row.service_version_id,
        format: SbomFormat::parse(&row.format)?,
        spec_version: row.spec_version,
        sha256: row.sha256,
        size_bytes: row.size_bytes,
        status: SbomStatus::parse(&row.status)?,
        component_count: row.component_count,
        licenses: row.licenses,
        error,
        current: row.current,
        uploaded_at: UNIX_EPOCH + Duration::from_micros(micros),
        uploaded_by: Actor {
            kind: if row.by_kind == "apiKey" {
                ActorKind::ApiKey
            } else {
                ActorKind::User
            },
            id: row.by_id,
            display_name: row.by_name,
        },
    })
}

fn items(rows: Vec<Row>) -> Result<Vec<SbomItem>, SbomError> {
    rows.into_iter()
        .map(|row| item(row).ok_or(SbomError::Unavailable))
        .collect()
}

#[derive(QueryableByName)]
struct Archived {
    #[diesel(sql_type = Bool)]
    archived: bool,
}

#[derive(QueryableByName)]
struct Existing {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    status: String,
    #[diesel(sql_type = Bool)]
    current: bool,
}

#[derive(QueryableByName)]
struct Made {
    #[diesel(sql_type = Text)]
    id: String,
}

#[derive(QueryableByName)]
struct Content {
    #[diesel(sql_type = Binary)]
    content: Vec<u8>,
    #[diesel(sql_type = Text)]
    media_type: String,
    #[diesel(sql_type = Text)]
    sha256: String,
}

async fn fetch(
    conn: &mut diesel_async::AsyncPgConnection,
    id: &str,
) -> Result<Option<SbomItem>, diesel::result::Error> {
    let rows: Vec<Row> = sql_query(format!("{SELECT_ITEM} WHERE s.id = $1::uuid"))
        .bind::<Text, _>(id.to_owned())
        .load(conn)
        .await?;
    Ok(rows.into_iter().next().and_then(item))
}

impl SbomRepository for PgSbomRepository {
    fn version_state<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<Option<bool>, SbomError>> {
        Box::pin(async move {
            let id = service_version_id.to_owned();
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    sql_query("SELECT archived FROM service_versions WHERE id = $1::uuid")
                        .bind::<Text, _>(id)
                        .load::<Archived>(conn)
                        .await
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            Ok(rows.first().map(|row| row.archived))
        })
    }

    fn store<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        sbom: NewSbom,
        actor: Actor,
    ) -> Fut<'a, Result<(SbomItem, StoreOutcome), SbomError>> {
        Box::pin(async move {
            let version = service_version_id.to_owned();
            let done: Result<(SbomItem, StoreOutcome), SbomError> =
                db::with_tenant(&self.pool, tenant, move |conn| {
                    async move {
                        // One upload per version at a time.
                        let locked: Vec<Archived> = sql_query(
                            "SELECT archived FROM service_versions WHERE id = $1::uuid FOR UPDATE",
                        )
                        .bind::<Text, _>(version.clone())
                        .load(conn)
                        .await?;
                        match locked.first() {
                            None => return Ok(Err(SbomError::NotFound)),
                            Some(row) if row.archived => return Ok(Err(SbomError::Archived)),
                            Some(_) => {}
                        }
                        sql_query(
                            "INSERT INTO sbom_files (tenant_id, content, media_type) \
                             VALUES (current_tenant_id(), $1, $2) ON CONFLICT DO NOTHING",
                        )
                        .bind::<Binary, _>(sbom.bytes.clone())
                        .bind::<Text, _>(sbom.header.format.media_type().to_owned())
                        .execute(conn)
                        .await?;
                        let known: Vec<Existing> = sql_query(
                            "SELECT id::text AS id, status, current FROM sboms \
                             WHERE service_version_id = $1::uuid AND file_sha256 = sha256($2) \
                             ORDER BY uploaded_at DESC, id DESC",
                        )
                        .bind::<Text, _>(version.clone())
                        .bind::<Binary, _>(sbom.bytes.clone())
                        .load(conn)
                        .await?;
                        // The current revision, or a revision still waiting or
                        // failed, already stands for these bytes.
                        let parsed_earlier = known
                            .iter()
                            .find(|row| row.status == "parsed" && !row.current);
                        let standing = known
                            .iter()
                            .find(|row| row.current)
                            .or_else(|| known.first().filter(|_| parsed_earlier.is_none()));
                        if let Some(row) = standing {
                            return Ok(match fetch(conn, &row.id).await? {
                                Some(found) => Ok((found, StoreOutcome::Existing)),
                                None => Err(SbomError::Unavailable),
                            });
                        }
                        let (kind, id, name) = (
                            match actor.kind {
                                ActorKind::ApiKey => "apiKey",
                                ActorKind::User => "user",
                            },
                            actor.id,
                            actor.display_name,
                        );
                        let made: Vec<Made> = if let Some(source) = parsed_earlier {
                            // Bytes parsed before: a new current revision with the same result.
                            sql_query(
                                "UPDATE sboms SET current = false WHERE current AND service_version_id = $1::uuid",
                            )
                            .bind::<Text, _>(version.clone())
                            .execute(conn)
                            .await?;
                            sql_query(
                                "INSERT INTO sboms (tenant_id, service_version_id, file_sha256, format, spec_version, status, \
                                   component_count, licenses, current, uploaded_by_kind, uploaded_by_id, uploaded_by_name) \
                                 SELECT tenant_id, service_version_id, file_sha256, format, spec_version, 'parsed', \
                                   component_count, licenses, true, $2, $3, $4 FROM sboms WHERE id = $1::uuid \
                                 RETURNING id::text AS id",
                            )
                            .bind::<Text, _>(source.id.clone())
                            .bind::<Text, _>(kind.to_owned())
                            .bind::<Text, _>(id.clone())
                            .bind::<Text, _>(name.clone())
                            .load(conn)
                            .await?
                        } else {
                            sql_query(
                                "INSERT INTO sboms (tenant_id, service_version_id, file_sha256, format, spec_version, \
                                   uploaded_by_kind, uploaded_by_id, uploaded_by_name) \
                                 VALUES (current_tenant_id(), $1::uuid, sha256($2), $3, $4, $5, $6, $7) \
                                 RETURNING id::text AS id",
                            )
                            .bind::<Text, _>(version.clone())
                            .bind::<Binary, _>(sbom.bytes.clone())
                            .bind::<Text, _>(sbom.header.format.as_str().to_owned())
                            .bind::<Text, _>(sbom.header.spec_version.clone())
                            .bind::<Text, _>(kind.to_owned())
                            .bind::<Text, _>(id.clone())
                            .bind::<Text, _>(name.clone())
                            .load(conn)
                            .await?
                        };
                        let Some(made) = made.first() else {
                            return Ok(Err(SbomError::Unavailable));
                        };
                        if parsed_earlier.is_some() {
                            // The same bytes were parsed before: the result of this version is
                            // written again from them, in this transaction, so the revision is
                            // current with its own content at once (REQ-SBOM-003).
                            let parsed = match sbom.header.format {
                                SbomFormat::Cyclonedx => parse_cyclonedx(&sbom.bytes),
                                SbomFormat::Spdx => parse_spdx(&sbom.bytes),
                            };
                            let Ok(parsed) = parsed else {
                                return Ok(Err(SbomError::Unavailable));
                            };
                            write_parsed(
                                conn,
                                made.id.clone(),
                                version.clone(),
                                Uploader {
                                    kind: kind.to_owned(),
                                    id: id.clone(),
                                    name: name.clone(),
                                },
                                parsed,
                            )
                            .await?;
                        } else {
                            // A new document waits for the worker (ADR 0006), in the same transaction.
                            sql_query(
                                "INSERT INTO jobs (tenant_id, kind, payload) \
                                 VALUES (current_tenant_id(), 'parse_sbom', jsonb_build_object('sbomId', $1::text))",
                            )
                            .bind::<Text, _>(made.id.clone())
                            .execute(conn)
                            .await?;
                        }
                        Ok(match fetch(conn, &made.id).await? {
                            Some(found) => Ok((found, StoreOutcome::Created)),
                            None => Err(SbomError::Unavailable),
                        })
                    }
                    .boxed()
                })
                .await
                .map_err(error)?;
            done
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        limit: u32,
        after: Option<&'a SbomAfter>,
    ) -> Fut<'a, Result<Vec<SbomItem>, SbomError>> {
        Box::pin(async move {
            let version = service_version_id.to_owned();
            let after = after.cloned();
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let (micros, id) = after.unwrap_or((i64::MAX / 1000, String::new()));
                    let bounded = !id.is_empty();
                    let text = format!(
                        "{SELECT_ITEM} WHERE s.service_version_id = $1::uuid \
                         AND ($2 = false OR (s.uploaded_at, s.id) < (timestamptz 'epoch' + $3 * interval '1 microsecond', $4::uuid)) \
                         ORDER BY s.uploaded_at DESC, s.id DESC LIMIT $5"
                    );
                    sql_query(text)
                        .bind::<Text, _>(version)
                        .bind::<Bool, _>(bounded)
                        .bind::<BigInt, _>(micros)
                        .bind::<Text, _>(if bounded {
                            id
                        } else {
                            "00000000-0000-0000-0000-000000000000".to_owned()
                        })
                        .bind::<BigInt, _>(i64::from(limit))
                        .load::<Row>(conn)
                        .await
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            items(rows)
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<SbomItem>, SbomError>> {
        Box::pin(async move {
            let id = id.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { fetch(conn, &id).await }.boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn content<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<SbomContent>, SbomError>> {
        Box::pin(async move {
            let id = id.to_owned();
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    sql_query(
                        "SELECT f.content, f.media_type, encode(f.sha256, 'hex') AS sha256 \
                         FROM sboms s JOIN sbom_files f ON f.tenant_id = s.tenant_id AND f.sha256 = s.file_sha256 \
                         WHERE s.id = $1::uuid",
                    )
                    .bind::<Text, _>(id)
                    .load::<Content>(conn)
                    .await
                }
                .boxed()
            })
            .await
            .map_err(error)?;
            Ok(rows.into_iter().next().map(|row| SbomContent {
                bytes: row.content,
                media_type: row.media_type,
                sha256: row.sha256,
            }))
        })
    }
}
