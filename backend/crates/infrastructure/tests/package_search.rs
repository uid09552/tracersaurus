//! Package search against a real Postgres, as the application role (task T8.1,
//! REQ-PKG-001, REQ-PKG-002): the scenario table, filters, tags, sorts and
//! paging, `dependentCount`, tag keys and tenant isolation.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependencies::{Dependencies, TargetInput},
    package_search::{
        PackageQuery, PackageSearch, PackageSort, PackageView, SearchError, TagKeyQuery, TagScope,
    },
    packages::Packages,
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgDependencyRepository, PgPackageRepository, PgPackageSearchRepository, PgProjectRepository,
    PgServiceRepository, PgTenantRepository, PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const AT: u64 = 1_800_000_000_000_000;

struct Fixture {
    db: TestDb,
    packages: Packages,
    deps: Dependencies,
    search: PackageSearch,
    acme: AuthContext,
    globex: AuthContext,
    versions: PgVersionRepository,
    service: String,
}

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

fn context(tenant: TenantId, name: &str) -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: tenant,
        tenant: TenantName::new(name)?,
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
    })
}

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
    let project = PgProjectRepository::new(pool.clone())
        .create(
            &acme,
            ProjectRecord {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: vec!["dev".to_owned()],
                actor: actor(),
                at: UNIX_EPOCH + Duration::from_micros(AT),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .project
        .id;
    let service = PgServiceRepository::new(pool.clone())
        .create(
            &acme,
            ServiceRecord {
                project_id: project,
                name: "shop".to_owned(),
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
        deps: Dependencies::new(
            Arc::new(PgDependencyRepository::new(pool.clone())),
            Packages::new(Arc::new(PgPackageRepository::new(pool.clone()))),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_micros(AT))),
            Arc::new(TracingAuditLog),
        ),
        packages: Packages::new(Arc::new(PgPackageRepository::new(pool.clone()))),
        search: PackageSearch::new(Arc::new(PgPackageSearchRepository::new(pool.clone()))),
        versions: PgVersionRepository::new(pool),
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        service,
        db,
    })
}

fn query() -> PackageQuery {
    PackageQuery {
        purl: None,
        q: None,
        kind: None,
        version: None,
        tags: vec![],
        sort: PackageSort::Name,
        descending: false,
        limit: 50,
        after: None,
        purl_match: None,
    }
}

impl Fixture {
    async fn register(&self, purl: &str) -> Result<String, Box<dyn std::error::Error>> {
        let parsed = tracersaurus_domain::Purl::normalize(purl)?;
        Ok(self
            .packages
            .register(
                &self.acme.tenant_id,
                Some(purl),
                parsed.kind(),
                parsed.name(),
                parsed.version().unwrap_or(""),
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            .id)
    }

    async fn version(&self, name: &str) -> Result<String, Box<dyn std::error::Error>> {
        Ok(self
            .versions
            .create(
                &self.acme.tenant_id,
                VersionRecord {
                    service_id: self.service.clone(),
                    version: name.to_owned(),
                    sort: sort_key(name),
                    release_notes: None,
                    tags: BTreeMap::new(),
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(AT),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            .id)
    }

    async fn find(&self, query: PackageQuery) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let rows = self
            .search
            .search(&self.acme, query)
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(rows.iter().map(label).collect())
    }

    async fn seed(&self) -> TestResult {
        for purl in [
            "pkg:npm/lodash@4.17.21",
            "pkg:npm/lodash@4.17.20",
            "pkg:npm/lodash.merge@4.6.2",
            "pkg:cargo/serde@1.0.200",
        ] {
            self.register(purl).await?;
        }
        Ok(())
    }

    async fn sql(&self, statement: String) -> TestResult {
        let mut owner = self.db.owner().await?;
        sql_query(statement).execute(&mut owner).await?;
        Ok(())
    }
}

fn label(p: &PackageView) -> String {
    format!("{} {}", p.name, p.version.clone().unwrap_or_default())
}

#[tokio::test]
async fn the_scenario_table_of_packages_feature() -> TestResult {
    let f = fixture().await?;
    f.seed().await?;
    let purl = |text: &str| PackageQuery {
        purl: Some(text.to_owned()),
        ..query()
    };
    assert_eq!(
        f.find(purl("pkg:npm/lodash")).await?,
        ["lodash 4.17.20", "lodash 4.17.21"]
    );
    assert_eq!(
        f.find(purl("pkg:npm/lodash@4.17.21")).await?,
        ["lodash 4.17.21"]
    );
    assert_eq!(
        f.find(purl("pkg:npm/lodash@4.17.21?x=1")).await?,
        ["lodash 4.17.21"]
    );
    assert_eq!(
        f.find(PackageQuery {
            q: Some("lodash".to_owned()),
            ..query()
        })
        .await?,
        ["lodash 4.17.20", "lodash 4.17.21", "lodash.merge 4.6.2"]
    );
    assert_eq!(
        f.find(PackageQuery {
            kind: Some("cargo".to_owned()),
            ..query()
        })
        .await?,
        ["serde 1.0.200"]
    );
    assert_eq!(
        f.find(PackageQuery {
            q: Some("LODASH".to_owned()),
            version: Some("4.17.21".to_owned()),
            ..query()
        })
        .await?,
        ["lodash 4.17.21"]
    );
    f.db.drop().await
}

#[tokio::test]
async fn a_namespace_matches_q_and_wildcards_are_text() -> TestResult {
    let f = fixture().await?;
    f.register("pkg:maven/org.apache.logging/log4j-core@2.20.0")
        .await?;
    f.register("pkg:npm/a_b@1.0.0").await?;
    f.register("pkg:npm/axb@1.0.0").await?;
    assert_eq!(
        f.find(PackageQuery {
            q: Some("apache".to_owned()),
            ..query()
        })
        .await?,
        ["log4j-core 2.20.0"]
    );
    assert_eq!(
        f.find(PackageQuery {
            q: Some("a_b".to_owned()),
            ..query()
        })
        .await?,
        ["a_b 1.0.0"]
    );
    assert!(
        f.find(PackageQuery {
            q: Some("%".to_owned()),
            ..query()
        })
        .await?
        .is_empty()
    );
    f.db.drop().await
}

#[tokio::test]
async fn tag_filters_are_anded_and_key_only_matches_any_value() -> TestResult {
    let f = fixture().await?;
    f.seed().await?;
    f.sql("UPDATE packages SET tags = '{\"license\": \"MIT\", \"team\": \"web\"}' WHERE name = 'lodash' AND version = '4.17.21'".to_owned()).await?;
    f.sql(
        "UPDATE packages SET tags = '{\"license\": \"Apache-2.0\"}' WHERE name = 'serde'"
            .to_owned(),
    )
    .await?;
    let tags = |t: &[&str]| PackageQuery {
        tags: t.iter().map(|s| (*s).to_owned()).collect(),
        ..query()
    };
    assert_eq!(
        f.find(tags(&["license"])).await?,
        ["lodash 4.17.21", "serde 1.0.200"]
    );
    assert_eq!(f.find(tags(&["license:MIT"])).await?, ["lodash 4.17.21"]);
    assert_eq!(
        f.find(tags(&["license", "team:web"])).await?,
        ["lodash 4.17.21"]
    );
    assert!(f.find(tags(&["license:MIT", "team:db"])).await?.is_empty());
    f.db.drop().await
}

#[tokio::test]
async fn sorts_and_cursors_page_through_every_row_once() -> TestResult {
    let f = fixture().await?;
    f.seed().await?;
    for (sort, descending) in [
        (PackageSort::Name, false),
        (PackageSort::Name, true),
        (PackageSort::Version, false),
        (PackageSort::Version, true),
    ] {
        let mut seen = Vec::new();
        let mut after = None;
        loop {
            let rows = f
                .search
                .search(
                    &f.acme,
                    PackageQuery {
                        sort,
                        descending,
                        limit: 2,
                        after: after.clone(),
                        ..query()
                    },
                )
                .await
                .map_err(|e| format!("{e:?}"))?;
            let page: Vec<&PackageView> = rows.iter().take(2).collect();
            let Some(last) = page.last() else { break };
            after = Some(match sort {
                PackageSort::Name => (
                    last.name.clone(),
                    last.version.clone().unwrap_or_default(),
                    last.id.clone(),
                ),
                PackageSort::Version => (
                    last.version.clone().unwrap_or_default(),
                    last.name.clone(),
                    last.id.clone(),
                ),
            });
            seen.extend(page.iter().map(|p| label(p)));
            if rows.len() <= 2 {
                break;
            }
        }
        assert_eq!(seen.len(), 4, "{sort:?} {descending}");
        let mut unique = seen.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), 4, "{sort:?} {descending}: no row twice");
        let mut by_name = seen.clone();
        by_name.sort();
        if sort == PackageSort::Name {
            if descending {
                by_name.reverse();
            }
            assert_eq!(seen, by_name, "{sort:?} {descending}");
        }
    }
    f.db.drop().await
}

#[tokio::test]
async fn dependent_count_counts_versions_once_and_skips_archived_ones() -> TestResult {
    let f = fixture().await?;
    let (a, b, c) = (
        f.version("1.0.0").await?,
        f.version("2.0.0").await?,
        f.version("3.0.0").await?,
    );
    let lodash = |v: &str| TargetInput::Package {
        purl: format!("pkg:npm/lodash@{v}"),
    };
    for version in [&a, &b, &c] {
        f.deps
            .add(&f.acme, version, lodash("4.17.21"))
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    f.deps
        .add(
            &f.acme,
            &a,
            TargetInput::Package {
                purl: "pkg:npm/lodash@4.17.21?other=1".to_owned(),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.sql(format!(
        "UPDATE service_versions SET archived = true WHERE id = '{c}'"
    ))
    .await?;
    let rows = f
        .search
        .search(
            &f.acme,
            PackageQuery {
                q: Some("lodash".to_owned()),
                ..query()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].dependent_count, 2);
    let one = f
        .search
        .get(&f.acme, &rows[0].id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((one.dependent_count, one.etag().as_str()), (2, "\"1\""));
    assert_eq!(
        (one.kind.as_str(), one.key.as_str()),
        ("npm", "pkg:npm/lodash@4.17.21")
    );
    f.db.drop().await
}

#[tokio::test]
async fn another_tenant_sees_none_of_it() -> TestResult {
    let f = fixture().await?;
    f.seed().await?;
    let id = f.register("pkg:npm/lodash@4.17.21").await?;
    assert!(
        f.search
            .search(&f.globex, query())
            .await
            .map_err(|e| format!("{e:?}"))?
            .is_empty()
    );
    assert_eq!(
        f.search.get(&f.globex, &id).await.err(),
        Some(SearchError::NotFound)
    );
    let keys = f
        .search
        .tag_keys(
            &f.globex,
            TagKeyQuery {
                scope: None,
                q: None,
                limit: 50,
                after: None,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(keys.is_empty());
    f.db.drop().await
}

#[tokio::test]
async fn tag_keys_count_resources_per_scope_and_skip_archived_ones() -> TestResult {
    let f = fixture().await?;
    f.seed().await?;
    let (a, b) = (f.version("1.0.0").await?, f.version("2.0.0").await?);
    f.sql("UPDATE packages SET tags = '{\"license\": \"MIT\"}' WHERE name = 'lodash'".to_owned())
        .await?;
    f.sql(format!("UPDATE service_versions SET tags = '{{\"commit\": \"abc\", \"license\": \"x\"}}' WHERE id IN ('{a}', '{b}')")).await?;
    f.sql(format!(
        "UPDATE service_versions SET archived = true WHERE id = '{b}'"
    ))
    .await?;
    f.sql(format!(
        "UPDATE services SET tags = '{{\"commit\": \"y\"}}' WHERE id = '{}'",
        f.service
    ))
    .await?;
    let keys = |scope: Option<TagScope>, q: Option<&str>| TagKeyQuery {
        scope,
        q: q.map(str::to_owned),
        limit: 50,
        after: None,
    };
    let all = f
        .search
        .tag_keys(&f.acme, keys(None, None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let pairs: Vec<(String, i64)> = all.into_iter().map(|k| (k.key, k.count)).collect();
    // commit: the service and one live version; license: two lodash packages and one live version
    assert_eq!(pairs, [("commit".to_owned(), 2), ("license".to_owned(), 3)]);
    let only = f
        .search
        .tag_keys(&f.acme, keys(Some(TagScope::Packages), None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        only.iter()
            .map(|k| (k.key.as_str(), k.count))
            .collect::<Vec<_>>(),
        [("license", 2)]
    );
    let prefix = f
        .search
        .tag_keys(&f.acme, keys(None, Some("LIC")))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(prefix.len(), 1);
    let page = f
        .search
        .tag_keys(
            &f.acme,
            TagKeyQuery {
                limit: 1,
                after: Some("commit".to_owned()),
                ..keys(None, None)
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(page.first().map(|k| k.key.as_str()), Some("license"));
    f.db.drop().await
}
