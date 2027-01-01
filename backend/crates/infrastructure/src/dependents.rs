//! Dependents in Postgres (task T8.2): the reverse of the dependency graph,
//! walked one level at a time like the forward graph (at most depth cap round
//! trips). A step back from a service version finds the versions that link to
//! it, and the versions and package edges that reach a package resolving to it
//! (REQ-DEP-007). A step back from a package in the context of one service
//! version finds that version's dependency on it, or the package that has an
//! edge to it in that version's SBOM. Each node is visited once, in ID order,
//! so a dependent's path is a shortest one with ties broken by ID.
//!
//! No flattened index yet: the walk uses the back indexes of `dependencies`
//! and `package_edges`. A flattened lookup table needs its own approved
//! migration and is added when this walk is measured to be too slow.

use std::{
    collections::{BTreeMap, HashMap},
    future::Future,
    pin::Pin,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use diesel::{
    QueryableByName,
    sql_types::{Array, BigInt, Bool, Text},
};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::dependents::{
    DEPTH_MAX, DependentError, DependentRepository, DependentRow, DependentSet, DependentTarget,
    NODES_MAX, Published,
};
use tracersaurus_application::stage_events::StageStatusItem;
use tracersaurus_domain::{StageState, TenantId, unix_micros};

use crate::{
    db::{self, DbError, Pool, TenantWork},
    dependency_graph::{RESOLVE, RESOLVED},
    stage_events::requirement,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type Done<T> = Result<Result<T, DependentError>, diesel::result::Error>;

/// Dependents, from Postgres.
#[derive(Clone)]
pub struct PgDependentRepository {
    pool: Pool,
}

impl PgDependentRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

/// A node of the reverse walk: a service version, or a package in the context
/// of the service version whose SBOM it was reached through (an empty context
/// is the package that was asked about, in every context).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Node {
    Version(String),
    Package { ctx: String, id: String },
}

#[derive(QueryableByName)]
struct StepRow {
    #[diesel(sql_type = Text)]
    from_kind: String,
    #[diesel(sql_type = Text)]
    from_ctx: String,
    #[diesel(sql_type = Text)]
    from_id: String,
    #[diesel(sql_type = Text)]
    to_kind: String,
    #[diesel(sql_type = Text)]
    to_ctx: String,
    #[diesel(sql_type = Text)]
    to_id: String,
}

impl StepRow {
    fn node(kind: &str, ctx: &str, id: &str) -> Node {
        if kind == "sv" {
            Node::Version(id.to_owned())
        } else {
            Node::Package {
                ctx: ctx.to_owned(),
                id: id.to_owned(),
            }
        }
    }
}

/// The versions in `$1` whose service is the only one with its purl (`mine`), and
/// the packages of their version strings with the purl cut before the version
/// (`theirs`). Both are materialized so that `packages` is read once per step:
/// joined directly, `split_part` (not leakproof under row-level security) made
/// the planner read it once per service (#263).
pub(crate) const RESOLVES_TO: &str = "WITH mine AS MATERIALIZED ( \
       SELECT v.id, v.version, s.purl FROM service_versions v \
       JOIN services s ON s.tenant_id = v.tenant_id AND s.id = v.service_id \
       WHERE v.tenant_id = current_tenant_id() AND v.id = ANY($1::text[]::uuid[]) AND s.purl IS NOT NULL \
         AND (SELECT count(*) FROM services s2 WHERE s2.tenant_id = s.tenant_id AND s2.purl = s.purl) = 1), \
     theirs AS MATERIALIZED ( \
       SELECT p.id, p.version, split_part(p.purl, '@', 1) AS purl FROM packages p \
       WHERE p.tenant_id = current_tenant_id() AND p.purl IS NOT NULL \
         AND p.version IN (SELECT version FROM mine))";

/// One step back from every node of the frontier.
async fn step(
    conn: &mut AsyncPgConnection,
    frontier: &[Node],
    // The most nodes a caller can use from the step back from the asked package.
    most: i64,
) -> Result<Vec<(Node, Node)>, diesel::result::Error> {
    let versions: Vec<String> = frontier
        .iter()
        .filter_map(|n| match n {
            Node::Version(id) => Some(id.clone()),
            Node::Package { .. } => None,
        })
        .collect();
    let asked: Vec<String> = frontier
        .iter()
        .filter_map(|n| match n {
            Node::Package { ctx, id } if ctx.is_empty() => Some(id.clone()),
            _ => None,
        })
        .collect();
    let (ctxs, packages): (Vec<String>, Vec<String>) = frontier
        .iter()
        .filter_map(|n| match n {
            Node::Package { ctx, id } if !ctx.is_empty() => Some((ctx.clone(), id.clone())),
            _ => None,
        })
        .unzip();
    let mut rows: Vec<StepRow> = Vec::new();
    if !versions.is_empty() {
        // Who links to the version, directly or through a package that resolves to it.
        rows.extend(
            diesel::sql_query(
                "SELECT 'sv'::text AS from_kind, ''::text AS from_ctx, d.target_service_version_id::text AS from_id, \
                    'sv'::text AS to_kind, ''::text AS to_ctx, d.service_version_id::text AS to_id \
                 FROM dependencies d \
                 WHERE d.tenant_id = current_tenant_id() AND d.target_service_version_id = ANY($1::text[]::uuid[])",
            )
            .bind::<Array<Text>, _>(&versions)
            .load::<StepRow>(conn)
            .await?,
        );
        rows.extend(
            diesel::sql_query(format!(
                "{RESOLVES_TO} \
                 SELECT 'sv'::text AS from_kind, ''::text AS from_ctx, m.id::text AS from_id, \
                    'sv'::text AS to_kind, ''::text AS to_ctx, d.service_version_id::text AS to_id \
                 FROM mine m \
                 JOIN theirs p ON p.version = m.version AND p.purl = m.purl \
                 JOIN dependencies d ON d.tenant_id = current_tenant_id() AND d.target_package_id = p.id"
            ))
            .bind::<Array<Text>, _>(&versions)
            .load::<StepRow>(conn)
            .await?,
        );
        // ... or an SBOM edge to a package that resolves to it: the parent, in that SBOM's context.
        rows.extend(
            diesel::sql_query(format!(
                "{RESOLVES_TO} \
                 SELECT 'sv'::text AS from_kind, ''::text AS from_ctx, m.id::text AS from_id, \
                    'pkg'::text AS to_kind, e.service_version_id::text AS to_ctx, e.parent_package_id::text AS to_id \
                 FROM mine m \
                 JOIN theirs p ON p.version = m.version AND p.purl = m.purl \
                 JOIN package_edges e ON e.tenant_id = current_tenant_id() AND e.child_package_id = p.id"
            ))
            .bind::<Array<Text>, _>(&versions)
            .load::<StepRow>(conn)
            .await?,
        );
    }
    if !asked.is_empty() {
        rows.extend(
            diesel::sql_query(
                // Distinct and limited on the IDs, before they become text:
                // the other way round sorts every dependent first.
                "SELECT 'pkg'::text AS from_kind, ''::text AS from_ctx, x.from_id::text AS from_id, \
                    'sv'::text AS to_kind, ''::text AS to_ctx, x.id::text AS to_id \
                 FROM (SELECT DISTINCT d.service_version_id AS id, d.target_package_id AS from_id \
                       FROM dependencies d \
                       WHERE d.tenant_id = current_tenant_id() AND d.target_package_id = ANY($1::text[]::uuid[]) \
                       ORDER BY 1, 2 LIMIT $2) x \
                 ORDER BY x.id",
            )
            .bind::<Array<Text>, _>(&asked)
            .bind::<BigInt, _>(most)
            .load::<StepRow>(conn)
            .await?,
        );
        rows.extend(
            diesel::sql_query(
                "SELECT 'pkg'::text AS from_kind, ''::text AS from_ctx, e.child_package_id::text AS from_id, \
                    'pkg'::text AS to_kind, e.service_version_id::text AS to_ctx, e.parent_package_id::text AS to_id \
                 FROM package_edges e \
                 WHERE e.tenant_id = current_tenant_id() AND e.child_package_id = ANY($1::text[]::uuid[]) \
                 ORDER BY to_ctx, to_id LIMIT $2",
            )
            .bind::<Array<Text>, _>(&asked)
            .bind::<BigInt, _>(most)
            .load::<StepRow>(conn)
            .await?,
        );
    }
    if !packages.is_empty() {
        rows.extend(
            diesel::sql_query(
                "SELECT 'pkg'::text AS from_kind, u.ctx::text AS from_ctx, u.id::text AS from_id, \
                    'sv'::text AS to_kind, ''::text AS to_ctx, d.service_version_id::text AS to_id \
                 FROM unnest($1::text[]::uuid[], $2::text[]::uuid[]) AS u(ctx, id) \
                 JOIN dependencies d ON d.tenant_id = current_tenant_id() \
                   AND d.service_version_id = u.ctx AND d.target_package_id = u.id",
            )
            .bind::<Array<Text>, _>(&ctxs)
            .bind::<Array<Text>, _>(&packages)
            .load::<StepRow>(conn)
            .await?,
        );
        rows.extend(
            diesel::sql_query(
                "SELECT 'pkg'::text AS from_kind, u.ctx::text AS from_ctx, u.id::text AS from_id, \
                    'pkg'::text AS to_kind, u.ctx::text AS to_ctx, e.parent_package_id::text AS to_id \
                 FROM unnest($1::text[]::uuid[], $2::text[]::uuid[]) AS u(ctx, id) \
                 JOIN package_edges e ON e.tenant_id = current_tenant_id() \
                   AND e.service_version_id = u.ctx AND e.child_package_id = u.id",
            )
            .bind::<Array<Text>, _>(&ctxs)
            .bind::<Array<Text>, _>(&packages)
            .load::<StepRow>(conn)
            .await?,
        );
    }
    Ok(rows
        .iter()
        .map(|r| {
            (
                StepRow::node(&r.from_kind, &r.from_ctx, &r.from_id),
                StepRow::node(&r.to_kind, &r.to_ctx, &r.to_id),
            )
        })
        .collect())
}

#[derive(QueryableByName)]
struct Name {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    name: String,
}

#[derive(QueryableByName)]
struct VersionRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    service_id: String,
    #[diesel(sql_type = Text)]
    service_name: String,
    #[diesel(sql_type = Text)]
    project_id: String,
    #[diesel(sql_type = Text)]
    project_name: String,
    #[diesel(sql_type = Text)]
    version: String,
    #[diesel(sql_type = Bool)]
    archived: bool,
    #[diesel(sql_type = Text)]
    sort_key: String,
}

#[derive(QueryableByName)]
struct ResolvedTo {
    #[diesel(sql_type = diesel::sql_types::Nullable<Text>)]
    resolved: Option<String>,
}

async fn read(
    conn: &mut AsyncPgConnection,
    target: &DependentTarget,
    transitive: bool,
) -> Done<Option<DependentSet>> {
    diesel::sql_query("SET LOCAL statement_timeout = '5000ms'")
        .execute(conn)
        .await?;
    // The asked-for node, its label, and the nodes it is the same as.
    let (asked, asked_label, mut frontier) = match target {
        DependentTarget::Package(id) => {
            let names: Vec<Name> =
                diesel::sql_query("SELECT id::text AS id, name FROM packages WHERE id = $1::uuid")
                    .bind::<Text, _>(id)
                    .load(conn)
                    .await?;
            let Some(found) = names.into_iter().next() else {
                return Ok(Ok(None));
            };
            let asked = Node::Package {
                ctx: String::new(),
                id: id.clone(),
            };
            let mut start = vec![asked.clone()];
            // A package that is a service version is also asked for as that version.
            let resolved: Vec<ResolvedTo> = diesel::sql_query(format!(
                "SELECT {RESOLVED} FROM packages p {RESOLVE} WHERE p.id = $1::uuid"
            ))
            .bind::<Text, _>(id)
            .load(conn)
            .await?;
            if let Some(version) = resolved.into_iter().find_map(|r| r.resolved) {
                start.push(Node::Version(version));
            }
            (asked, found.name, start)
        }
        DependentTarget::ServiceVersion(id) => {
            let names: Vec<Name> = diesel::sql_query(
                "SELECT v.id::text AS id, s.name AS name FROM service_versions v \
                 JOIN services s ON s.id = v.service_id WHERE v.id = $1::uuid",
            )
            .bind::<Text, _>(id)
            .load(conn)
            .await?;
            let Some(found) = names.into_iter().next() else {
                return Ok(Ok(None));
            };
            let asked = Node::Version(id.clone());
            (asked.clone(), found.name, vec![asked])
        }
    };
    let starts = frontier.clone();

    // Reverse breadth first: `reached` holds each node's depth and the node it was reached from.
    let max_depth = if transitive { DEPTH_MAX } else { 1 };
    let limit = usize::try_from(NODES_MAX).unwrap_or(usize::MAX);
    let mut reached: BTreeMap<Node, (u32, Node)> = BTreeMap::new();
    let mut truncated = false;
    // One more than the walk keeps, plus the rows it skips as the asked node.
    let most = i64::from(NODES_MAX) + i64::try_from(starts.len()).unwrap_or(0) + 1;
    for depth in 1..=max_depth {
        frontier.sort();
        let mut steps = step(conn, &frontier, most).await?;
        steps.sort();
        let mut next = Vec::new();
        for (from, to) in steps {
            if starts.contains(&to) || reached.contains_key(&to) {
                continue;
            }
            if reached.len() >= limit {
                truncated = true;
                break;
            }
            // A package that is the same as the asked version counts as the asked node.
            let from = if starts.contains(&from) {
                asked.clone()
            } else {
                from
            };
            reached.insert(to.clone(), (depth, from));
            next.push(to);
        }
        if truncated || next.is_empty() {
            break;
        }
        frontier = next;
        if depth == max_depth && transitive {
            // Something is cut when another step back would still find a node.
            frontier.sort();
            truncated = step(conn, &frontier, most)
                .await?
                .iter()
                .any(|(_, to)| !starts.contains(to) && !reached.contains_key(to));
        }
    }

    // Names for every node on a path.
    let package_ids: Vec<String> = reached
        .iter()
        .flat_map(|(n, (_, p))| [n, p])
        .filter_map(|n| match n {
            Node::Package { id, .. } => Some(id.clone()),
            Node::Version(_) => None,
        })
        .collect();
    let packages: HashMap<String, String> = diesel::sql_query(
        "SELECT id::text AS id, name FROM packages WHERE id = ANY($1::text[]::uuid[])",
    )
    .bind::<Array<Text>, _>(&package_ids)
    .load::<Name>(conn)
    .await?
    .into_iter()
    .map(|r| (r.id, r.name))
    .collect();
    let dependents: Vec<String> = reached
        .keys()
        .filter_map(|n| match n {
            Node::Version(id) => Some(id.clone()),
            Node::Package { .. } => None,
        })
        .collect();
    let details: Vec<VersionRow> = diesel::sql_query(
        "SELECT v.id::text AS id, v.service_id::text AS service_id, s.name AS service_name, \
                pr.id::text AS project_id, pr.name AS project_name, v.version, v.archived, v.sort_key \
         FROM service_versions v JOIN services s ON s.id = v.service_id \
         JOIN projects pr ON pr.id = s.project_id WHERE v.id = ANY($1::text[]::uuid[])",
    )
    .bind::<Array<Text>, _>(&dependents)
    .load(conn)
    .await?;
    let mut services: HashMap<String, String> = details
        .iter()
        .map(|d| (d.id.clone(), d.service_name.clone()))
        .collect();
    if let Node::Version(id) = &asked {
        services.insert(id.clone(), asked_label.clone());
    }
    let label = |node: &Node| match node {
        Node::Version(id) => services.get(id).cloned().unwrap_or_default(),
        Node::Package { id, .. } => packages.get(id).cloned().unwrap_or_default(),
    };

    let mut rows: Vec<(String, VersionRow)> = Vec::new();
    for detail in details {
        let node = Node::Version(detail.id.clone());
        let Some((depth, _)) = reached.get(&node) else {
            return Ok(Err(DependentError::Unavailable));
        };
        let direct = *depth == 1;
        let mut path = Vec::new();
        if !direct {
            let mut at = node.clone();
            path.push(label(&at));
            while let Some((_, parent)) = reached.get(&at) {
                path.push(label(parent));
                at = parent.clone();
            }
            // The last parent is the asked-for node.
            if path.last().is_none_or(|l| l != &asked_label) {
                path.push(asked_label.clone());
            }
            path.truncate(10);
        }
        rows.push((path.join("\u{1f}"), detail));
    }
    // Project name, service name, version newest first, ID.
    rows.sort_by(|(_, a), (_, b)| {
        (
            &a.project_name,
            &a.service_name,
            std::cmp::Reverse(&a.sort_key),
            &a.id,
        )
            .cmp(&(
                &b.project_name,
                &b.service_name,
                std::cmp::Reverse(&b.sort_key),
                &b.id,
            ))
    });
    let rows = rows
        .into_iter()
        .map(|(path, d)| {
            let direct = path.is_empty();
            DependentRow {
                service_version_id: d.id,
                service_id: d.service_id,
                service_name: d.service_name,
                project_id: d.project_id,
                project_name: d.project_name,
                version: d.version,
                archived: d.archived,
                direct,
                path: if direct {
                    Vec::new()
                } else {
                    path.split('\u{1f}').map(str::to_owned).collect()
                },
            }
        })
        .collect();
    Ok(Ok(Some(DependentSet { rows, truncated })))
}

impl DependentRepository for PgDependentRepository {
    fn find<'a>(
        &'a self,
        tenant: &'a TenantId,
        target: &'a DependentTarget,
        transitive: bool,
    ) -> Fut<'a, Result<Option<DependentSet>, DependentError>> {
        Box::pin(async move {
            let target = target.clone();
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { read(conn, &target, transitive).await }.boxed()
            })
            .await
            .map_err(|_: DbError| DependentError::Unavailable)?
        })
    }

    fn published_at<'a>(
        &'a self,
        tenant: &'a TenantId,
        versions: &'a [String],
        at: SystemTime,
    ) -> Fut<'a, Result<Published, DependentError>> {
        Box::pin(async move {
            let versions = versions.to_vec();
            let micros = i64::try_from(unix_micros(at)).unwrap_or(i64::MAX);
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move { publications(conn, &versions, micros).await }.boxed()
            })
            .await
            .map_err(|_: DbError| DependentError::Unavailable)?;
            let mut found = Published::new();
            for row in rows {
                let at = time_of(row.released_micros);
                let (stages, released_at) = found.entry(row.id).or_default();
                if row.release_of_record {
                    *released_at = Some(at);
                }
                stages.push(StageStatusItem {
                    stage_id: row.stage_id,
                    stage_name: row.stage_name,
                    requirement: requirement(&row.requirement),
                    state: StageState::Released,
                    planned_date: None,
                    actual_at: Some(at),
                    rolled_back_at: None,
                });
            }
            Ok(found)
        })
    }
}

fn time_of(micros: i64) -> SystemTime {
    let offset = Duration::from_micros(micros.unsigned_abs());
    if micros < 0 {
        UNIX_EPOCH - offset
    } else {
        UNIX_EPOCH + offset
    }
}

#[derive(QueryableByName)]
struct PublicationRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    stage_id: String,
    #[diesel(sql_type = Text)]
    stage_name: String,
    #[diesel(sql_type = Text)]
    requirement: String,
    #[diesel(sql_type = Bool)]
    release_of_record: bool,
    #[diesel(sql_type = BigInt)]
    released_micros: i64,
}

/// The periods of `versions` that cover the time, in stage order; archived
/// stages too (`stage_publications`, ADR 0024).
async fn publications(
    conn: &mut AsyncPgConnection,
    versions: &[String],
    micros: i64,
) -> Result<Vec<PublicationRow>, diesel::result::Error> {
    diesel::sql_query(
        "SELECT c.service_version_id::text AS id, st.id::text AS stage_id, st.name AS stage_name, \
                COALESCE(r.requirement, 'optional') AS requirement, st.release_of_record, \
                (extract(epoch FROM c.released_at) * 1000000)::bigint AS released_micros \
         FROM stage_publications c \
         JOIN stages st ON st.id = c.stage_id \
         LEFT JOIN stage_rules r ON r.stage_id = c.stage_id AND r.service_id = c.service_id \
         WHERE c.service_version_id = ANY($1::text[]::uuid[]) \
           AND c.released_at <= TIMESTAMPTZ 'epoch' + $2 * INTERVAL '1 microsecond' \
           AND (c.rolled_back_at IS NULL \
                OR c.rolled_back_at > TIMESTAMPTZ 'epoch' + $2 * INTERVAL '1 microsecond') \
         ORDER BY c.service_version_id, st.position, st.id",
    )
    .bind::<Array<Text>, _>(versions)
    .bind::<BigInt, _>(micros)
    .load(conn)
    .await
}
