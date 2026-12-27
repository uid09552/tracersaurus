//! The dependency graph in Postgres (tasks T6.3 and T6.4): one reviewed raw-SQL module.
//!
//! The walk goes one level at a time, so there are at most `depth` plus one
//! round trips, whatever the shape of the graph. A level reads the direct
//! dependencies of the service versions on the frontier and the SBOM package
//! edges below the packages on it (only the edges of the revision the package
//! was reached through). A package that resolves to a registered service
//! version (cross-product resolution, REQ-DEP-007) is replaced by that service
//! version, and the walk continues into it. Each item is expanded once, so a
//! cycle ends and the work is bounded by nodes times depth, never the number
//! of paths. Both ends of a link are looked up through the tenant-first indexes;
//! the tenant filter is repeated in the SQL next to row-level security so the
//! planner can use them.
//!
//! The node cap is applied in Rust while the links are read in breadth-first
//! order. A statement timeout bounds the whole transaction.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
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

/// Cross-product resolution as a lateral join on the package alias `p`: `n`
/// is the number of services with the package's purl (without its version),
/// `sv` the version of that service with the package's version, if any. The
/// package resolves only when exactly one service matches and has the version.
/// The purl is computed in a sub-select: under row-level security an index is
/// not used through `split_part`, which is not leakproof (#263).
pub(crate) const RESOLVE: &str = "LEFT JOIN LATERAL ( \
        SELECT count(*) AS n, min(v.id::text) AS sv \
        FROM services rs \
        LEFT JOIN service_versions v ON v.service_id = rs.id AND v.version = p.version \
        WHERE p.purl IS NOT NULL AND rs.purl = (SELECT split_part(p.purl, '@', 1))) r ON true";
pub(crate) const RESOLVED: &str = "CASE WHEN r.n = 1 THEN r.sv END AS resolved";
pub(crate) const UNRESOLVED: &str =
    "COALESCE(r.n >= 1 AND (r.n > 1 OR r.sv IS NULL), false) AS unresolved";

#[derive(QueryableByName)]
struct LinkRow {
    #[diesel(sql_type = Text)]
    ctx: String,
    #[diesel(sql_type = Text)]
    from_kind: String,
    #[diesel(sql_type = Text)]
    from_id: String,
    #[diesel(sql_type = Text)]
    to_kind: String,
    #[diesel(sql_type = Text)]
    to_id: String,
    #[diesel(sql_type = Nullable<Text>)]
    resolved: Option<String>,
    #[diesel(sql_type = Bool)]
    unresolved: bool,
}

/// What the walk expands: a service version, or a package in the context of
/// the service version whose SBOM it was reached through.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Item {
    Version(String),
    Package { ctx: String, id: String },
}

impl Item {
    fn node_id(&self) -> String {
        match self {
            Self::Version(id) => node_id_of_version(id),
            Self::Package { id, .. } => node_id_of_package(id),
        }
    }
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

async fn links(
    conn: &mut AsyncPgConnection,
    frontier: &[Item],
) -> Result<Vec<LinkRow>, diesel::result::Error> {
    let versions: Vec<String> = frontier
        .iter()
        .filter_map(|i| match i {
            Item::Version(id) => Some(id.clone()),
            Item::Package { .. } => None,
        })
        .collect();
    let (ctxs, parents): (Vec<String>, Vec<String>) = frontier
        .iter()
        .filter_map(|i| match i {
            Item::Package { ctx, id } => Some((ctx.clone(), id.clone())),
            Item::Version(_) => None,
        })
        .unzip();
    let mut rows: Vec<LinkRow> = diesel::sql_query(format!(
        "SELECT d.service_version_id::text AS ctx, 'sv'::text AS from_kind, d.service_version_id::text AS from_id, \
            CASE WHEN d.target_package_id IS NULL THEN 'sv' ELSE 'pkg' END AS to_kind, \
            COALESCE(d.target_service_version_id, d.target_package_id)::text AS to_id, \
            {RESOLVED}, {UNRESOLVED} \
         FROM dependencies d \
         LEFT JOIN packages p ON p.tenant_id = d.tenant_id AND p.id = d.target_package_id \
         {RESOLVE} \
         WHERE d.tenant_id = current_tenant_id() AND d.service_version_id = ANY($1::text[]::uuid[]) \
         ORDER BY from_id, to_kind, to_id LIMIT $2"
    ))
    .bind::<Array<Text>, _>(&versions)
    .bind::<BigInt, _>(EDGE_LIMIT)
    .load(conn)
    .await?;
    if !parents.is_empty() {
        let more: Vec<LinkRow> = diesel::sql_query(format!(
            "SELECT e.service_version_id::text AS ctx, 'pkg'::text AS from_kind, e.parent_package_id::text AS from_id, \
                'pkg'::text AS to_kind, e.child_package_id::text AS to_id, \
                {RESOLVED}, {UNRESOLVED} \
             FROM unnest($1::text[]::uuid[], $2::text[]::uuid[]) AS u(ctx, parent) \
             JOIN package_edges e ON e.tenant_id = current_tenant_id() \
               AND e.service_version_id = u.ctx AND e.parent_package_id = u.parent \
             JOIN packages p ON p.tenant_id = e.tenant_id AND p.id = e.child_package_id \
             {RESOLVE} \
             ORDER BY from_id, to_id LIMIT $3"
        ))
        .bind::<Array<Text>, _>(&ctxs)
        .bind::<Array<Text>, _>(&parents)
        .bind::<BigInt, _>(EDGE_LIMIT)
        .load(conn)
        .await?;
        rows.extend(more);
    }
    Ok(rows)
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
    let cap = usize::try_from(depth).unwrap_or(10);
    let limit = usize::try_from(max_nodes).unwrap_or(usize::MAX);

    let root_item = Item::Version(root.to_owned());
    let root_id = root_item.node_id();
    let mut truncated = false;
    // Breadth first, the root first; no node is added past the cap.
    let mut order: Vec<(bool, String)> = vec![(false, root.to_owned())];
    let mut seen: BTreeSet<String> = BTreeSet::from([root_id.clone()]);
    let mut expanded: HashSet<Item> = HashSet::from([root_item.clone()]);
    let mut kept: BTreeSet<(String, String)> = BTreeSet::new();
    let mut unresolved: HashMap<String, bool> = HashMap::new();
    let mut frontier = vec![root_item];
    for level in 0..=cap {
        if frontier.is_empty() {
            break;
        }
        let mut rows = links(conn, &frontier).await?;
        truncated |= rows.len() >= usize::try_from(EDGE_LIMIT).unwrap_or(usize::MAX);
        if level == cap {
            // Something below the depth cap is cut when an item at the cap links further.
            truncated |= !rows.is_empty();
            break;
        }
        rows.sort_by(|a, b| {
            (&a.from_kind, &a.from_id, &a.to_kind, &a.to_id).cmp(&(
                &b.from_kind,
                &b.from_id,
                &b.to_kind,
                &b.to_id,
            ))
        });
        let mut next = Vec::new();
        for link in &rows {
            let from = if link.from_kind == "sv" {
                node_id_of_version(&link.from_id)
            } else {
                node_id_of_package(&link.from_id)
            };
            if !seen.contains(&from) {
                continue;
            }
            let item = match (&link.resolved, link.to_kind.as_str()) {
                (Some(version), _) => Item::Version(version.clone()),
                (None, "sv") => Item::Version(link.to_id.clone()),
                (None, _) => Item::Package {
                    ctx: link.ctx.clone(),
                    id: link.to_id.clone(),
                },
            };
            let to = item.node_id();
            if !seen.contains(&to) {
                if seen.len() >= limit {
                    truncated = true;
                    continue;
                }
                seen.insert(to.clone());
                match &item {
                    Item::Version(id) => order.push((false, id.clone())),
                    Item::Package { id, .. } => {
                        order.push((true, id.clone()));
                        unresolved.insert(id.clone(), link.unresolved);
                    }
                }
            }
            kept.insert((from, to));
            if expanded.insert(item.clone()) {
                next.push(item);
            }
        }
        frontier = next;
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
                unresolved: unresolved.get(id).copied().unwrap_or(false),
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
