//! Package search in Postgres (task T8.1). Tenant-scoped with row-level
//! security; every call goes through [`db::with_tenant`]. All values are bound
//! parameters; the statements are assembled from fixed fragments only.

use std::{collections::BTreeMap, future::Future, pin::Pin};

use diesel::{
    QueryableByName,
    pg::Pg,
    sql_types::{BigInt, Bool, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::package_search::{
    PackageQuery, PackageSearchRepository, PackageSort, PackageView, PurlMatch, SearchError,
    TagKeyQuery, TagKeyUsage, TagScope,
};
use tracersaurus_application::package_tags::{PackageTagError, PackageTagRepository};
use tracersaurus_domain::TenantId;

use crate::db::{self, DbError, Pool, TenantWork};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Package reads, from Postgres.
#[derive(Clone)]
pub struct PgPackageSearchRepository {
    pool: Pool,
}

impl PgPackageSearchRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

fn error(_: DbError) -> SearchError {
    SearchError::Unavailable
}

/// `%`, `_` and `\` in the text are text, not wildcards.
fn like_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

enum Value {
    Text(String),
    Number(i64),
    Flag(bool),
}

/// A statement with numbered parameters.
struct Statement {
    text: String,
    values: Vec<Value>,
}

impl Statement {
    fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            values: Vec::new(),
        }
    }

    /// The placeholder for a new value, with an optional cast.
    fn param(&mut self, value: Value, cast: &str) -> String {
        self.values.push(value);
        format!("${}{cast}", self.values.len())
    }

    fn and(&mut self, condition: &str) {
        self.text.push_str(" AND ");
        self.text.push_str(condition);
    }

    fn run(
        self,
    ) -> diesel::query_builder::BoxedSqlQuery<'static, Pg, diesel::query_builder::SqlQuery> {
        let mut query = diesel::sql_query(self.text).into_boxed::<Pg>();
        for value in self.values {
            query = match value {
                Value::Text(text) => query.bind::<Text, _>(text),
                Value::Number(number) => query.bind::<BigInt, _>(number),
                Value::Flag(flag) => query.bind::<Bool, _>(flag),
            };
        }
        query
    }
}

#[derive(QueryableByName)]
struct Row {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    key: String,
    #[diesel(sql_type = Nullable<Text>)]
    purl: Option<String>,
    #[diesel(sql_type = Bool)]
    purl_missing: bool,
    #[diesel(sql_type = Text)]
    kind: String,
    #[diesel(sql_type = Nullable<Text>)]
    namespace: Option<String>,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Text)]
    version: String,
    #[diesel(sql_type = Text)]
    tags: String,
    #[diesel(sql_type = BigInt)]
    dependent_count: i64,
    #[diesel(sql_type = BigInt)]
    rev: i64,
}

fn view(row: Row) -> PackageView {
    PackageView {
        id: row.id,
        key: row.key,
        purl: row.purl,
        purl_missing: row.purl_missing,
        kind: row.kind,
        namespace: row.namespace,
        name: row.name,
        version: Some(row.version).filter(|v| !v.is_empty()),
        tags: serde_json::from_str::<BTreeMap<String, String>>(&row.tags).unwrap_or_default(),
        dependent_count: row.dependent_count,
        rev: row.rev,
    }
}

const SELECT: &str = "SELECT p.id::text AS id, p.key AS key, p.purl AS purl, p.purl_missing AS purl_missing, \
     p.type AS kind, p.namespace AS namespace, p.name AS name, p.version AS version, p.tags::text AS tags, \
     (SELECT count(DISTINCT d.service_version_id) FROM dependencies d \
        JOIN service_versions v ON v.id = d.service_version_id \
        WHERE d.tenant_id = p.tenant_id AND d.target_package_id = p.id AND NOT v.archived) AS dependent_count, \
     p.rev AS rev FROM packages p WHERE true";

fn json_of(key: &str, value: &str) -> String {
    serde_json::to_string(&BTreeMap::from([(key, value)])).unwrap_or_else(|_| "{}".to_owned())
}

fn search_statement(query: &PackageQuery) -> Statement {
    let mut sql = Statement::new(SELECT);
    match &query.purl_match {
        Some(PurlMatch::Exact(key)) => {
            let key = sql.param(Value::Text(key.clone()), "");
            sql.and(&format!("p.key_hash = package_key_hash({key})"));
        }
        Some(PurlMatch::AllVersions(key)) => {
            let exact = sql.param(Value::Text(key.clone()), "");
            let prefix = sql.param(Value::Text(format!("{}@%", like_escape(key))), "");
            sql.and(&format!("(p.key = {exact} OR p.key LIKE {prefix})"));
        }
        None => {}
    }
    if let Some(q) = &query.q {
        let pattern = sql.param(Value::Text(like_escape(q)), "");
        sql.and(&format!(
            "(p.name ILIKE '%' || {pattern} || '%' OR p.namespace ILIKE '%' || {pattern} || '%')"
        ));
    }
    if let Some(kind) = &query.kind {
        let kind = sql.param(Value::Text(kind.clone()), "");
        sql.and(&format!("p.type = {kind}"));
    }
    if let Some(version) = &query.version {
        let version = sql.param(Value::Text(version.clone()), "");
        sql.and(&format!("p.version = {version}"));
    }
    for filter in query.filters() {
        match &filter.value {
            Some(value) => {
                let json = sql.param(Value::Text(json_of(&filter.key, value)), "::jsonb");
                sql.and(&format!("p.tags @> {json}"));
            }
            None => {
                let key = sql.param(Value::Text(filter.key.clone()), "");
                sql.and(&format!("jsonb_exists(p.tags, {key})"));
            }
        }
    }
    let (first, second) = match query.sort {
        PackageSort::Name => ("p.name", "p.version"),
        PackageSort::Version => ("p.version", "p.name"),
    };
    let (direction, compare) = if query.descending {
        ("DESC", "<")
    } else {
        ("ASC", ">")
    };
    if let Some((a, b, id)) = &query.after {
        let a = sql.param(Value::Text(a.clone()), "");
        let b = sql.param(Value::Text(b.clone()), "");
        let id = sql.param(Value::Text(id.clone()), "::uuid");
        sql.and(&format!(
            "({first}, {second}, p.id) {compare} ({a}, {b}, {id})"
        ));
    }
    let limit = sql.param(Value::Number(i64::from(query.limit) + 1), "");
    sql.text.push_str(&format!(
        " ORDER BY {first} {direction}, {second} {direction}, p.id {direction} LIMIT {limit}"
    ));
    sql
}

#[derive(QueryableByName)]
struct KeyRow {
    #[diesel(sql_type = Text)]
    key: String,
    #[diesel(sql_type = BigInt)]
    count: i64,
}

fn tag_key_statement(query: &TagKeyQuery) -> Statement {
    let mut sql = Statement::new("SELECT key, count(*)::bigint AS count FROM (");
    let on = |scope: TagScope| query.scope.is_none_or(|s| s == scope);
    let services = sql.param(Value::Flag(on(TagScope::Services)), "::bool");
    let versions = sql.param(Value::Flag(on(TagScope::ServiceVersions)), "::bool");
    let packages = sql.param(Value::Flag(on(TagScope::Packages)), "::bool");
    sql.text.push_str(&format!(
        "SELECT k AS key FROM services s, jsonb_object_keys(s.tags) k WHERE {services} AND NOT s.archived \
         UNION ALL SELECT k FROM service_versions v JOIN services s ON s.id = v.service_id, jsonb_object_keys(v.tags) k \
           WHERE {versions} AND NOT v.archived AND NOT s.archived \
         UNION ALL SELECT k FROM packages p, jsonb_object_keys(p.tags) k WHERE {packages}"
    ));
    sql.text.push_str(") t WHERE true");
    if let Some(q) = &query.q {
        let prefix = sql.param(Value::Text(like_escape(q)), "");
        sql.and(&format!("key ILIKE {prefix} || '%'"));
    }
    if let Some(after) = &query.after {
        let after = sql.param(Value::Text(after.clone()), "");
        sql.and(&format!("key > {after}"));
    }
    let limit = sql.param(Value::Number(i64::from(query.limit) + 1), "");
    sql.text
        .push_str(&format!(" GROUP BY key ORDER BY key LIMIT {limit}"));
    sql
}

impl PackageSearchRepository for PgPackageSearchRepository {
    fn search<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a PackageQuery,
    ) -> Fut<'a, Result<Vec<PackageView>, SearchError>> {
        Box::pin(async move {
            let statement = search_statement(query);
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move { statement.run().load::<Row>(conn).await }.boxed()
            })
            .await
            .map_err(error)?;
            Ok(rows.into_iter().map(view).collect())
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<PackageView>, SearchError>> {
        Box::pin(async move {
            let mut statement = Statement::new(SELECT);
            let id = statement.param(Value::Text(id.to_owned()), "::uuid");
            statement.and(&format!("p.id = {id}"));
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move { statement.run().load::<Row>(conn).await }.boxed()
            })
            .await
            .map_err(error)?;
            Ok(rows.into_iter().next().map(view))
        })
    }

    fn tag_keys<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a TagKeyQuery,
    ) -> Fut<'a, Result<Vec<TagKeyUsage>, SearchError>> {
        Box::pin(async move {
            let statement = tag_key_statement(query);
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move { statement.run().load::<KeyRow>(conn).await }.boxed()
            })
            .await
            .map_err(error)?;
            Ok(rows
                .into_iter()
                .map(|row| TagKeyUsage {
                    key: row.key,
                    count: row.count,
                })
                .collect())
        })
    }
}

impl PackageTagRepository for PgPackageSearchRepository {
    fn set_tags<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_rev: i64,
        tags: &'a BTreeMap<String, String>,
    ) -> Fut<'a, Result<PackageView, PackageTagError>> {
        Box::pin(async move {
            let json = serde_json::to_string(tags).unwrap_or_else(|_| "{}".to_owned());
            let mut statement = Statement::new(
                "UPDATE packages SET tags = $1::jsonb, rev = rev + 1 WHERE id = $2::uuid AND rev = $3 RETURNING id::text AS id",
            );
            statement.values.push(Value::Text(json));
            statement.values.push(Value::Text(id.to_owned()));
            statement.values.push(Value::Number(expected_rev));
            let changed = db::with_tenant(&self.pool, tenant, move |conn| {
                async move { statement.run().load::<Changed>(conn).await }.boxed()
            })
            .await
            .map_err(|_| PackageTagError::Unavailable)?;
            if !changed.iter().any(|row| !row.id.is_empty()) {
                // Either the counter moved or the package is gone.
                return Err(match self.get(tenant, id).await {
                    Ok(Some(_)) => PackageTagError::PreconditionFailed,
                    Ok(None) => PackageTagError::NotFound,
                    Err(_) => PackageTagError::Unavailable,
                });
            }
            self.get(tenant, id)
                .await
                .map_err(|_| PackageTagError::Unavailable)?
                .ok_or(PackageTagError::NotFound)
        })
    }
}

#[derive(QueryableByName)]
struct Changed {
    #[diesel(sql_type = Text)]
    id: String,
}
