//! The dependency graph in Postgres (task T6.3): one reviewed raw-SQL module.
//!
//! The walk is a `WITH RECURSIVE` over service-version links only (packages are
//! leaves until the SBOM parser records what they depend on, T7.3). It selects
//! `(version, depth)` with `UNION`, not `UNION ALL`, so a node reached twice at
//! one depth is expanded once, and the depth cap ends every cycle: the work is
//! at most nodes times depth, never the number of paths. Both ends of a link
//! are looked up through the `(tenant_id, service_version_id)` index, tenant
//! first. The tenant filter is repeated in the SQL next to row-level security
//! so the planner can use that index.
//!
//! The node cap is applied in Rust while reading the edges in breadth-first
//! order. A statement timeout bounds the whole transaction.

use std::{
    collections::{BTreeSet, HashMap},
    future::Future,
    pin::Pin,
};

use diesel::{
    QueryableByName,
    sql_types::{Array, BigInt, Bool, Integer, Nullable, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::dependency_graph::{
    Graph, GraphError, GraphNode, GraphRepository, node_id_of_package, node_id_of_version,
};
use tracersaurus_domain::TenantId;

use crate::db::{self, DbError, Pool, TenantWork};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type Done<T> = Result<Result<T, GraphError>, diesel::result::Error>;

/// The most edges read for one graph. Reaching it counts as a cut.
const EDGE_LIMIT: i64 = 60_000;

/// Graph reads, from Postgres.
#[derive(Clone)]
pub struct PgGraphRepository {
    pool: Pool,
}

impl PgGraphRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

fn error(_: DbError) -> GraphError {
    GraphError::Unavailable
}

/// The walk, shared by both statements: `first` is every reachable version with
/// its shortest depth. `$1` root, `$2` depth cap.
const WALK: &str = "WITH RECURSIVE walk(sv, depth) AS ( \
        SELECT $1::uuid, 0 \
        UNION \
        SELECT d.target_service_version_id, w.depth + 1 \
        FROM walk w \
        JOIN dependencies d ON d.tenant_id = current_tenant_id() AND d.service_version_id = w.sv \
        WHERE w.depth < $2 AND d.target_service_version_id IS NOT NULL \
    ), first AS (SELECT sv, min(depth) AS depth FROM walk GROUP BY sv)";

#[derive(QueryableByName)]
struct EdgeRow {
    #[diesel(sql_type = Text)]
    from_id: String,
    #[diesel(sql_type = Text)]
    to_kind: String,
    #[diesel(sql_type = Text)]
    to_id: String,
}

#[derive(QueryableByName)]
struct Found {
    #[diesel(sql_type = Integer)]
    one: i32,
}

#[derive(QueryableByName)]
struct VersionRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    service_name: String,
    #[diesel(sql_type = Text)]
    version: String,
}

#[derive(QueryableByName)]
struct PackageRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    key: String,
    #[diesel(sql_type = Nullable<Text>)]
    purl: Option<String>,
    #[diesel(sql_type = Bool)]
    purl_missing: bool,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Text)]
    version: String,
}

impl GraphRepository for PgGraphRepository {
    fn below<'a>(
        &'a self,
        tenant: &'a TenantId,
        root: &'a str,
        depth: u32,
        max_nodes: u32,
    ) -> Fut<'a, Result<Graph, GraphError>> {
        Box::pin(async move {
            let root = root.to_owned();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { read(conn, &root, depth, max_nodes).await }.boxed()
            })
            .await
            .map_err(error)?
        })
    }
}

async fn read(conn: &mut AsyncPgConnection, root: &str, depth: u32, max_nodes: u32) -> Done<Graph> {
    diesel::sql_query("SET LOCAL statement_timeout = '5000ms'")
        .execute(conn)
        .await?;
    let exists: Vec<Found> =
        diesel::sql_query("SELECT 1 AS one FROM service_versions WHERE id = $1::uuid")
            .bind::<Text, _>(root)
            .load(conn)
            .await?;
    if !exists.iter().any(|row| row.one == 1) {
        return Ok(Err(GraphError::NotFound));
    }
    let cap = i32::try_from(depth).unwrap_or(10);
    let edges: Vec<EdgeRow> = diesel::sql_query(format!(
        "{WALK} SELECT DISTINCT f.depth AS depth, d.service_version_id::text AS from_id, \
            CASE WHEN d.target_package_id IS NULL THEN 'sv' ELSE 'pkg' END AS to_kind, \
            COALESCE(d.target_service_version_id, d.target_package_id)::text AS to_id \
         FROM first f \
         JOIN dependencies d ON d.tenant_id = current_tenant_id() AND d.service_version_id = f.sv \
         WHERE f.depth < $2 \
         ORDER BY depth, from_id, to_kind, to_id \
         LIMIT $3"
    ))
    .bind::<Text, _>(root)
    .bind::<Integer, _>(cap)
    .bind::<BigInt, _>(EDGE_LIMIT)
    .load(conn)
    .await?;
    let mut truncated = i64::try_from(edges.len()).is_ok_and(|n| n >= EDGE_LIMIT);
    // Something below the depth cap is cut when a version at the cap links further.
    let beyond: Vec<Found> = diesel::sql_query(format!(
        "{WALK} SELECT 1 AS one FROM first f \
         JOIN dependencies d ON d.tenant_id = current_tenant_id() AND d.service_version_id = f.sv \
         WHERE f.depth = $2 LIMIT 1"
    ))
    .bind::<Text, _>(root)
    .bind::<Integer, _>(cap)
    .load(conn)
    .await?;
    truncated |= beyond.iter().any(|row| row.one == 1);

    // Breadth first, the root first; stop adding nodes at the cap.
    let limit = usize::try_from(max_nodes).unwrap_or(usize::MAX);
    let root_id = node_id_of_version(root);
    let mut order: Vec<(bool, String)> = vec![(false, root.to_owned())];
    let mut seen: BTreeSet<String> = BTreeSet::from([root_id.clone()]);
    let mut kept: BTreeSet<(String, String)> = BTreeSet::new();
    for edge in &edges {
        let from = node_id_of_version(&edge.from_id);
        if !seen.contains(&from) {
            continue;
        }
        let is_package = edge.to_kind == "pkg";
        let to = if is_package {
            node_id_of_package(&edge.to_id)
        } else {
            node_id_of_version(&edge.to_id)
        };
        if !seen.contains(&to) {
            if seen.len() >= limit {
                truncated = true;
                continue;
            }
            seen.insert(to.clone());
            order.push((is_package, edge.to_id.clone()));
        }
        kept.insert((from, to));
    }

    let version_ids: Vec<String> = order.iter().filter(|n| !n.0).map(|n| n.1.clone()).collect();
    let package_ids: Vec<String> = order.iter().filter(|n| n.0).map(|n| n.1.clone()).collect();
    let versions: HashMap<String, VersionRow> = diesel::sql_query(
        "SELECT v.id::text AS id, s.name AS service_name, v.version AS version \
         FROM service_versions v JOIN services s ON s.id = v.service_id \
         WHERE v.id = ANY($1::text[]::uuid[])",
    )
    .bind::<Array<Text>, _>(&version_ids)
    .load::<VersionRow>(conn)
    .await?
    .into_iter()
    .map(|row| (row.id.clone(), row))
    .collect();
    let packages: HashMap<String, PackageRow> = diesel::sql_query(
        "SELECT id::text AS id, key, purl, purl_missing, name, version FROM packages \
         WHERE id = ANY($1::text[]::uuid[])",
    )
    .bind::<Array<Text>, _>(&package_ids)
    .load::<PackageRow>(conn)
    .await?
    .into_iter()
    .map(|row| (row.id.clone(), row))
    .collect();

    let mut nodes = Vec::with_capacity(order.len());
    for (is_package, id) in &order {
        let node = if *is_package {
            packages.get(id).map(|p| GraphNode::Package {
                id: p.id.clone(),
                key: p.key.clone(),
                purl: p.purl.clone(),
                purl_missing: p.purl_missing,
                name: p.name.clone(),
                version: Some(p.version.clone()).filter(|v| !v.is_empty()),
            })
        } else {
            versions.get(id).map(|v| GraphNode::ServiceVersion {
                id: v.id.clone(),
                service_name: v.service_name.clone(),
                version: v.version.clone(),
            })
        };
        match node {
            Some(node) => nodes.push(node),
            None => return Ok(Err(GraphError::Unavailable)),
        }
    }
    Ok(Ok(Graph {
        root_id,
        depth,
        truncated,
        nodes,
        edges: kept.into_iter().collect(),
    }))
}
