//! The releases overview against a real Postgres, as the application role
//! (REQ-REL-001 to 004 and 010): what is in a range, how links are read and
//! resolved, what is left out, the most per side and tenant isolation.

mod common;

use std::{
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::FixedClock,
    release_overview::{
        LINKS_MAX, ReleaseDetail, ReleaseOverview, ReleaseOverviewError, ReleasePage, ReleaseQuery,
        ReleaseSort,
    },
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{LinkState, ReleaseStatus, Role, TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgReleaseOverviewRepository, PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

/// 2027-01-04T10:00:00Z.
const TODAY: u64 = 1_799_056_800;
const ACTOR: &str = "'user', 'u', 'U'";

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = Text)]
    id: String,
}

struct Fixture {
    db: TestDb,
    owner: AsyncPgConnection,
    overview: ReleaseOverview,
    acme: AuthContext,
    globex: AuthContext,
}

fn context(tenant: TenantId, name: &str) -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: tenant,
        tenant: TenantName::new(name)?,
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Reader".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
    })
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 4,
        connect_timeout: Duration::from_secs(2),
    })?;
    let tenants = PgTenantRepository::new(pool.clone());
    let mut contexts = Vec::new();
    for name in ["acme", "globex"] {
        let id = tenants
            .create(&NewTenant {
                name: TenantName::new(name)?,
                display_name: None,
            })
            .await
            .map_err(|e| format!("{e:?}"))?
            .id;
        contexts.push(context(id, name)?);
    }
    let globex = contexts.pop().ok_or("no tenant")?;
    let acme = contexts.pop().ok_or("no tenant")?;
    Ok(Fixture {
        owner: db.owner().await?,
        overview: ReleaseOverview::new(
            Arc::new(PgReleaseOverviewRepository::new(pool)),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(TODAY))),
        ),
        db,
        acme,
        globex,
    })
}

impl Fixture {
    async fn id(&mut self, sql: String) -> Result<String, Box<dyn std::error::Error>> {
        Ok(sql_query(sql).get_result::<Id>(&mut self.owner).await?.id)
    }

    async fn run(&mut self, sql: String) -> TestResult {
        sql_query(sql).execute(&mut self.owner).await?;
        Ok(())
    }

    /// A project with the stages "qa" and "prod", the latter of record.
    async fn project(&mut self, name: &str) -> Result<String, Box<dyn std::error::Error>> {
        let tenant = self.acme.tenant_id.as_str().to_owned();
        self.project_of(&tenant, name).await
    }

    async fn project_of(
        &mut self,
        tenant: &str,
        name: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let id = self
            .id(format!(
                "INSERT INTO projects (tenant_id, name, created_by_kind, created_by_id, created_by_name) \
                 VALUES ('{tenant}', '{name}', {ACTOR}) RETURNING id::text AS id"
            ))
            .await?;
        self.run(format!(
            "INSERT INTO stages (tenant_id, project_id, name, position, release_of_record, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT '{tenant}', '{id}', s.name, s.position, s.name = 'prod', {ACTOR} \
             FROM (VALUES ('qa', 0), ('prod', 1)) AS s(name, position)"
        ))
        .await?;
        Ok(id)
    }

    /// The version of the service of that name, both made as needed.
    async fn version(
        &mut self,
        project: &str,
        service: &str,
        version: &str,
    ) -> Result<String, Box<dyn std::error::Error>> {
        let found: Option<Id> = sql_query(format!(
            "SELECT id::text AS id FROM services WHERE project_id = '{project}' AND name = '{service}'"
        ))
        .load::<Id>(&mut self.owner)
        .await?
        .into_iter()
        .next();
        let service_id = match found {
            Some(row) => row.id,
            None => {
                self.id(format!(
                    "INSERT INTO services (tenant_id, project_id, name, purl, created_by_kind, \
                       created_by_id, created_by_name) \
                     SELECT tenant_id, id, '{service}', 'pkg:generic/{service}', {ACTOR} \
                     FROM projects WHERE id = '{project}' RETURNING id::text AS id"
                ))
                .await?
            }
        };
        self.id(format!(
            "INSERT INTO service_versions (tenant_id, project_id, service_id, version, \
               sort_parseable, sort_key, tags, created_by_kind, created_by_id, created_by_name) \
             SELECT tenant_id, project_id, id, '{version}', true, '{version}', \
               '{{\"docs\":\"https://wiki.example/{service}\"}}', {ACTOR} \
             FROM services WHERE id = '{service_id}' RETURNING id::text AS id"
        ))
        .await
    }

    /// A live `planned` or `released` event at the stage of that name.
    async fn event(&mut self, version: &str, stage: &str, kind: &str, day: &str) -> TestResult {
        let (planned, actual) = match kind {
            "planned" => (format!("'{day}'"), "NULL".to_owned()),
            _ => ("NULL".to_owned(), format!("'{day}T12:00:00Z'")),
        };
        self.run(format!(
            "INSERT INTO stage_events (tenant_id, project_id, service_version_id, stage_id, kind, \
               planned_date, actual_at, source, recorded_at, recorded_by_kind, recorded_by_id, recorded_by_name) \
             SELECT v.tenant_id, v.project_id, v.id, s.id, '{kind}', {planned}, {actual}, 'ci', now(), {ACTOR} \
             FROM service_versions v JOIN stages s ON s.project_id = v.project_id AND s.name = '{stage}' \
             WHERE v.id = '{version}'"
        ))
        .await
    }

    async fn planned(&mut self, version: &str, day: &str) -> TestResult {
        self.event(version, "prod", "planned", day).await
    }

    /// A link by hand.
    async fn link(&mut self, from: &str, to: &str) -> TestResult {
        self.run(format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, \
               source, created_by_kind, created_by_id, created_by_name) \
             SELECT tenant_id, id, '{to}', 'manual', {ACTOR} FROM service_versions WHERE id = '{from}'"
        ))
        .await
    }

    /// A link of the version's SBOM to a package with that purl and version.
    async fn sbom_link(&mut self, from: &str, purl: &str, version: &str) -> TestResult {
        let tenant = self
            .id(format!(
                "SELECT tenant_id::text AS id FROM service_versions WHERE id = '{from}'"
            ))
            .await?;
        let package = self
            .id(format!(
                "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name, version) \
                 VALUES ('{tenant}', '{purl}@{version}', '{purl}@{version}', false, 'generic', 'p', '{version}') \
                 ON CONFLICT (tenant_id, key_hash) DO UPDATE SET name = 'p' RETURNING id::text AS id"
            ))
            .await?;
        self.run(format!(
            "INSERT INTO sbom_files (tenant_id, content, media_type) \
             VALUES ('{tenant}', '\\x7b7d', 'application/vnd.cyclonedx+json') ON CONFLICT DO NOTHING"
        ))
        .await?;
        let sbom = self
            .id(format!(
                "INSERT INTO sboms (tenant_id, service_version_id, file_sha256, format, \
                   uploaded_by_kind, uploaded_by_id, uploaded_by_name) \
                 SELECT '{tenant}', '{from}', sha256, 'cyclonedx', {ACTOR} FROM sbom_files \
                 WHERE tenant_id = '{tenant}' LIMIT 1 RETURNING id::text AS id"
            ))
            .await?;
        self.run(format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source, \
               sbom_id, created_by_kind, created_by_id, created_by_name) \
             VALUES ('{tenant}', '{from}', '{package}', 'sbom', '{sbom}', {ACTOR})"
        ))
        .await
    }

    async fn list(&self, query: ReleaseQuery) -> Result<ReleasePage, Box<dyn std::error::Error>> {
        Ok(self
            .overview
            .list(&self.acme, query)
            .await
            .map_err(|e| format!("{e:?}"))?)
    }

    async fn get(&self, id: &str) -> Result<ReleaseDetail, Box<dyn std::error::Error>> {
        Ok(self
            .overview
            .get(&self.acme, id)
            .await
            .map_err(|e| format!("{e:?}"))?)
    }

    async fn done(self) -> TestResult {
        drop(self.owner);
        self.db.drop().await
    }
}

fn january() -> ReleaseQuery {
    ReleaseQuery::range("2027-01-01", "2027-01-31")
}

fn names(page: &ReleasePage) -> Vec<String> {
    page.items
        .iter()
        .map(|i| format!("{} {}", i.head.service_name, i.head.version))
        .collect()
}

#[tokio::test]
async fn req_rel_001_one_entry_per_release_with_filters_and_pages() -> TestResult {
    let mut f = fixture().await?;
    let shop = f.project("shop").await?;
    let platform = f.project("platform").await?;
    let checkout = f.version(&shop, "checkout", "3.4.0").await?;
    f.event(&checkout, "qa", "released", "2027-01-02").await?;
    f.planned(&checkout, "2027-01-08").await?;
    let auth = f.version(&platform, "auth", "2.8.0").await?;
    f.event(&auth, "qa", "planned", "2027-01-07").await?;
    // Outside the range.
    let cart = f.version(&shop, "cart", "2.0.0").await?;
    f.planned(&cart, "2027-03-01").await?;
    // Withdrawn: the version, the service and the project.
    let old = f.version(&shop, "cart", "1.9.0").await?;
    f.planned(&old, "2027-01-08").await?;
    f.run(format!(
        "UPDATE service_versions SET archived = true WHERE id = '{old}'"
    ))
    .await?;
    let gone = f.version(&shop, "gone", "1.0.0").await?;
    f.planned(&gone, "2027-01-08").await?;
    f.run("UPDATE services SET archived = true WHERE name = 'gone'".to_owned())
        .await?;
    let closed = f.project("closed").await?;
    let shut = f.version(&closed, "shut", "1.0.0").await?;
    f.planned(&shut, "2027-01-08").await?;
    f.run("UPDATE projects SET archived = true WHERE name = 'closed'".to_owned())
        .await?;

    let page = f.list(january()).await?;
    assert_eq!(names(&page), ["auth 2.8.0", "checkout 3.4.0"]);
    let entry = &page.items[1];
    let stages: Vec<&str> = entry.stages.iter().map(|s| s.stage_name.as_str()).collect();
    assert_eq!(stages, ["qa", "prod"]);
    assert_eq!(entry.status, ReleaseStatus::Open);
    assert_eq!(
        entry.next_stage.as_ref().map(|n| n.planned_date.as_str()),
        Some("2027-01-08")
    );
    assert_eq!(entry.head.project_name, "shop");
    assert_eq!(
        entry.head.tags.get("docs").map(String::as_str),
        Some("https://wiki.example/checkout")
    );
    assert_eq!(page.counts.open, 2);
    assert_eq!(page.counts.due_soon, 2);

    let prod = f
        .id(format!(
            "SELECT id::text AS id FROM stages WHERE project_id = '{shop}' AND name = 'prod'"
        ))
        .await?;
    for (query, expected) in [
        (
            ReleaseQuery {
                project_id: Some(platform.clone()),
                ..january()
            },
            "auth 2.8.0",
        ),
        (
            ReleaseQuery {
                stage_id: Some(prod),
                ..january()
            },
            "checkout 3.4.0",
        ),
        (
            ReleaseQuery {
                q: Some("AUTH".to_owned()),
                ..january()
            },
            "auth 2.8.0",
        ),
    ] {
        assert_eq!(names(&f.list(query).await?), [expected]);
    }

    let first = ReleaseQuery {
        sort: ReleaseSort::ServiceName,
        limit: 1,
        ..january()
    };
    let page = f.list(first.clone()).await?;
    assert_eq!(names(&page), ["auth 2.8.0"]);
    let second = ReleaseQuery {
        after: page.next,
        ..first
    };
    let page = f.list(second).await?;
    assert_eq!(names(&page), ["checkout 3.4.0"]);
    assert_eq!(page.next, None);
    f.done().await
}

#[tokio::test]
async fn req_rel_004_links_are_direct_resolved_and_marked() -> TestResult {
    let mut f = fixture().await?;
    let shop = f.project("shop").await?;
    let platform = f.project("platform").await?;
    let checkout = f.version(&shop, "checkout", "3.4.0").await?;
    f.planned(&checkout, "2027-01-08").await?;
    let auth = f.version(&platform, "auth", "2.8.0").await?;
    f.planned(&auth, "2027-01-11").await?;
    let mail = f.version(&platform, "mail", "1.0.0").await?;
    let pay = f.version(&platform, "pay", "5.0.0").await?;
    f.event(&pay, "prod", "released", "2027-01-02").await?;
    let web = f.version(&shop, "web", "4.2.0").await?;
    f.planned(&web, "2027-01-05").await?;
    let app = f.version(&shop, "app", "1.0.0").await?;
    let old = f.version(&shop, "old", "0.9.0").await?;

    // By hand and by SBOM: one link with both origins.
    f.link(&checkout, &auth).await?;
    f.sbom_link(&checkout, "pkg:generic/auth", "2.8.0").await?;
    f.link(&checkout, &mail).await?;
    // Only by SBOM.
    f.sbom_link(&checkout, "pkg:generic/pay", "5.0.0").await?;
    // A third-party package, an unknown version of a service and the release itself.
    f.sbom_link(&checkout, "pkg:npm/lodash", "4.17.21").await?;
    f.sbom_link(&checkout, "pkg:generic/pay", "9.9.9").await?;
    f.sbom_link(&checkout, "pkg:generic/checkout", "3.4.0")
        .await?;
    // Downstream: by hand, by SBOM and a withdrawn one.
    f.link(&web, &checkout).await?;
    f.sbom_link(&app, "pkg:generic/checkout", "3.4.0").await?;
    f.link(&old, &checkout).await?;
    f.run(format!(
        "UPDATE service_versions SET archived = true WHERE id IN ('{mail}', '{old}')"
    ))
    .await?;

    let detail = f.get(&checkout).await?;
    let upstream: Vec<(&str, bool, bool, bool, Option<LinkState>)> = detail
        .upstream
        .iter()
        .map(|l| {
            (
                l.row.service_name.as_str(),
                l.row.manual,
                l.row.sbom,
                l.row.withdrawn,
                l.comparison.as_ref().map(|c| c.state),
            )
        })
        .collect();
    assert_eq!(
        upstream,
        [
            ("auth", true, true, false, Some(LinkState::AtRisk)),
            ("mail", true, false, true, None),
            ("pay", false, true, false, Some(LinkState::Ready)),
        ]
    );
    assert!(detail.upstream[1].row.archived);
    let risk = detail
        .release
        .first_risk
        .as_ref()
        .and_then(|l| l.comparison.clone());
    let risk = risk.ok_or("at risk")?;
    assert_eq!(
        (risk.stage_name.as_str(), risk.planned_date.as_deref()),
        ("prod", Some("2027-01-11"))
    );
    let downstream: Vec<(&str, Option<LinkState>)> = detail
        .downstream
        .iter()
        .map(|l| {
            (
                l.row.service_name.as_str(),
                l.comparison.as_ref().map(|c| c.state),
            )
        })
        .collect();
    // web is due on the 5th, checkout on the 8th: a risk for web.
    assert_eq!(
        downstream,
        [("web", Some(LinkState::AtRisk)), ("app", None)]
    );
    assert_eq!(detail.release.upstream_count, 3);
    assert_eq!(detail.release.downstream_count, 2);
    assert!(!detail.release.links_truncated);
    assert!(!detail.release.head.withdrawn);

    let listed = f.list(january()).await?;
    let entry = listed
        .items
        .iter()
        .find(|i| i.head.service_version_id == checkout)
        .ok_or("listed")?;
    assert_eq!((entry.upstream_count, entry.downstream_count), (3, 2));
    assert!(entry.first_risk.is_some());

    // A withdrawn release is shown and marked.
    let detail = f.get(&mail).await?;
    assert!(detail.release.head.withdrawn);
    assert_eq!(detail.downstream.len(), 1);

    // Two services with one purl: a package resolves to neither.
    f.version(&shop, "auth-copy", "2.8.0").await?;
    f.run("UPDATE services SET purl = 'pkg:generic/auth' WHERE name = 'auth-copy'".to_owned())
        .await?;
    let detail = f.get(&checkout).await?;
    let auth_link = &detail.upstream[0].row;
    assert!(auth_link.manual && !auth_link.sbom);
    f.done().await
}

#[tokio::test]
async fn req_rel_004_at_most_a_hundred_links_a_side() -> TestResult {
    let mut f = fixture().await?;
    let shop = f.project("shop").await?;
    let hub = f.version(&shop, "hub", "1.0.0").await?;
    f.planned(&hub, "2027-01-08").await?;
    for n in 0..=LINKS_MAX {
        let other = f.version(&shop, "other", &format!("1.{n}.0")).await?;
        f.link(&other, &hub).await?;
        let needed = f.version(&shop, "needed", &format!("1.{n}.0")).await?;
        f.link(&hub, &needed).await?;
    }
    let detail = f.get(&hub).await?;
    assert_eq!(detail.upstream.len(), LINKS_MAX);
    assert_eq!(detail.downstream.len(), LINKS_MAX);
    assert!(detail.release.links_truncated);
    let page = f.list(january()).await?;
    let entry = &page.items[0];
    assert_eq!(entry.upstream_count, LINKS_MAX);
    assert_eq!(entry.downstream_count, LINKS_MAX);
    assert!(entry.links_truncated);
    f.done().await
}

/// Several packages can be one service version (their purls differ in
/// qualifiers), so a dependent can have many rows for one release.
#[tokio::test]
async fn req_rel_004_dependents_are_counted_however_many_packages_link_them() -> TestResult {
    let mut f = fixture().await?;
    let shop = f.project("shop").await?;
    let hub = f.version(&shop, "hub", "1.0.0").await?;
    f.planned(&hub, "2027-01-08").await?;
    let tenant = f.acme.tenant_id.as_str().to_owned();
    f.run(format!(
        "INSERT INTO packages (tenant_id, key, purl, purl_missing, type, name, version) \
         SELECT '{tenant}', k, k, false, 'generic', 'hub', '1.0.0' \
         FROM (SELECT 'pkg:generic/hub@1.0.0?arch=' || n AS k FROM generate_series(1, 6) n) x"
    ))
    .await?;
    for n in 0..=LINKS_MAX {
        let other = f.version(&shop, "other", &format!("1.{n}.0")).await?;
        f.run(format!(
            "INSERT INTO dependencies (tenant_id, service_version_id, target_package_id, source, \
               created_by_kind, created_by_id, created_by_name) \
             SELECT tenant_id, '{other}', id, 'manual', {ACTOR} FROM packages WHERE name = 'hub'"
        ))
        .await?;
    }
    let detail = f.get(&hub).await?;
    assert_eq!(detail.downstream.len(), LINKS_MAX);
    assert!(detail.release.links_truncated);
    f.done().await
}

#[tokio::test]
async fn req_rel_010_another_tenant_sees_nothing() -> TestResult {
    let mut f = fixture().await?;
    let shop = f.project("shop").await?;
    let secret = f.version(&shop, "secret", "1.0.0").await?;
    f.planned(&secret, "2027-01-08").await?;
    // The same purls in the other tenant, depending on the same version string.
    let other = f.globex.tenant_id.as_str().to_owned();
    let theirs = f.project_of(&other, "theirs").await?;
    let mine = f.version(&theirs, "mine", "1.0.0").await?;
    f.planned(&mine, "2027-01-08").await?;
    f.sbom_link(&mine, "pkg:generic/secret", "1.0.0").await?;

    let got = f.overview.get(&f.globex, &secret).await;
    assert_eq!(got.err(), Some(ReleaseOverviewError::NotFound));
    let page = f
        .overview
        .list(&f.globex, january())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(names(&page), ["mine 1.0.0"]);
    assert_eq!(page.counts.open, 1);
    assert_eq!(page.items[0].upstream_count, 0);
    let detail = f
        .overview
        .get(&f.globex, &mine)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(detail.upstream.is_empty() && detail.downstream.is_empty());
    let detail = f.get(&secret).await?;
    assert!(detail.upstream.is_empty() && detail.downstream.is_empty());
    f.done().await
}
