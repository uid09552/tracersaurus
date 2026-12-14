//! Package tags against a real Postgres, as the application role (task T8.3,
//! REQ-PKG-004): replacing tags, the ETag counter, stale and concurrent writers,
//! and tenant isolation.

mod common;

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use diesel::{QueryableByName, sql_query, sql_types::BigInt};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    package_search::{PackageQuery, PackageSearch, PackageSort},
    package_tags::{PackageTagError, PackageTags},
    packages::Packages,
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgPackageRepository, PgPackageSearchRepository, PgTenantRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(QueryableByName)]
struct Counter {
    #[diesel(sql_type = BigInt)]
    rev: i64,
}

struct Fixture {
    db: TestDb,
    packages: Packages,
    search: PackageSearch,
    repository: Arc<PgPackageSearchRepository>,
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
        display_name: "Release Manager".to_owned(),
        role: Role::User,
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
    Ok(Fixture {
        packages: Packages::new(Arc::new(PgPackageRepository::new(pool.clone()))),
        search: PackageSearch::new(Arc::new(PgPackageSearchRepository::new(pool.clone()))),
        repository: Arc::new(PgPackageSearchRepository::new(pool)),
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        db,
    })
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

fn tags(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect()
}

async fn tagger(f: &Fixture) -> PackageTags {
    PackageTags::new(f.repository.clone(), Arc::new(TracingAuditLog))
}

#[tokio::test]
async fn tags_replace_the_old_ones_bump_the_etag_and_are_searchable() -> TestResult {
    let f = fixture().await?;
    let id = f.register("pkg:npm/lodash@4.17.21").await?;
    let tagger = tagger(&f).await;
    let first = tagger
        .set(
            &f.acme,
            &id,
            Some("\"1\""),
            tags(&[
                ("license-file", "https://example.org/lodash/LICENSE"),
                ("team", "web"),
            ]),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(first.etag(), "\"2\"");
    assert_eq!(first.tags.len(), 2);
    let found = f
        .search
        .search(
            &f.acme,
            PackageQuery {
                tags: vec!["license-file".to_owned()],
                ..query()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(found.len(), 1);
    let second = tagger
        .set(&f.acme, &id, Some("\"2\""), tags(&[("team", "db")]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        (second.etag().as_str(), second.tags),
        ("\"3\"", tags(&[("team", "db")]))
    );
    let cleared = tagger
        .set(&f.acme, &id, Some("\"3\""), tags(&[]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(cleared.tags.is_empty());
    f.db.drop().await
}

#[tokio::test]
async fn a_stale_missing_or_malformed_etag_changes_nothing() -> TestResult {
    let f = fixture().await?;
    let id = f.register("pkg:npm/lodash@4.17.21").await?;
    let tagger = tagger(&f).await;
    tagger
        .set(&f.acme, &id, Some("\"1\""), tags(&[("a", "1")]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        tagger
            .set(&f.acme, &id, Some("\"1\""), tags(&[("a", "2")]))
            .await
            .err(),
        Some(PackageTagError::PreconditionFailed)
    );
    assert_eq!(
        tagger
            .set(&f.acme, &id, None, tags(&[("a", "2")]))
            .await
            .err(),
        Some(PackageTagError::PreconditionRequired)
    );
    assert_eq!(
        tagger
            .set(&f.acme, &id, Some("*"), tags(&[("a", "2")]))
            .await
            .err(),
        Some(PackageTagError::BadIfMatch)
    );
    let now = f
        .search
        .get(&f.acme, &id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((now.tags, now.rev), (tags(&[("a", "1")]), 2));
    f.db.drop().await
}

#[tokio::test]
async fn broken_tags_are_unprocessable_and_checked_after_the_etag() -> TestResult {
    let f = fixture().await?;
    let id = f.register("pkg:npm/lodash@4.17.21").await?;
    let tagger = tagger(&f).await;
    let bad = tagger
        .set(&f.acme, &id, Some("\"1\""), tags(&[("Bad Key", "x")]))
        .await
        .err();
    assert!(matches!(bad, Some(PackageTagError::Invalid(_))));
    let stale_and_bad = tagger
        .set(&f.acme, &id, Some("\"9\""), tags(&[("Bad Key", "x")]))
        .await
        .err();
    assert_eq!(stale_and_bad, Some(PackageTagError::PreconditionFailed));
    f.db.drop().await
}

#[tokio::test]
async fn two_writers_with_one_etag_have_exactly_one_winner() -> TestResult {
    let f = fixture().await?;
    let id = f.register("pkg:npm/lodash@4.17.21").await?;
    let tagger = Arc::new(tagger(&f).await);
    let calls = (0..8).map(|n| {
        let (tagger, who, id) = (tagger.clone(), f.acme.clone(), id.clone());
        tokio::spawn(async move {
            tagger
                .set(
                    &who,
                    &id,
                    Some("\"1\""),
                    tags(&[("writer", &n.to_string())]),
                )
                .await
        })
    });
    let mut won = 0;
    for call in calls {
        match call.await? {
            Ok(_) => won += 1,
            Err(PackageTagError::PreconditionFailed) => {}
            Err(other) => return Err(format!("{other:?}").into()),
        }
    }
    assert_eq!(won, 1);
    let mut owner = f.db.owner().await?;
    let stored: Vec<Counter> = sql_query("SELECT rev FROM packages")
        .load(&mut owner)
        .await?;
    assert_eq!(
        stored.iter().map(|c| c.rev).collect::<Vec<_>>(),
        [2],
        "one bump, one row"
    );
    assert_eq!(
        f.search
            .get(&f.acme, &id)
            .await
            .map_err(|e| format!("{e:?}"))?
            .rev,
        2
    );
    f.db.drop().await
}

#[tokio::test]
async fn another_tenant_cannot_tag_and_unknown_packages_are_not_found() -> TestResult {
    let f = fixture().await?;
    let id = f.register("pkg:npm/lodash@4.17.21").await?;
    let tagger = tagger(&f).await;
    assert_eq!(
        tagger
            .set(&f.globex, &id, Some("\"1\""), tags(&[("a", "1")]))
            .await
            .err(),
        Some(PackageTagError::NotFound)
    );
    assert_eq!(
        tagger
            .set(&f.acme, "nope", Some("\"1\""), tags(&[]))
            .await
            .err(),
        Some(PackageTagError::NotFound)
    );
    assert_eq!(
        tagger
            .set(
                &f.acme,
                "99999999-9999-4999-8999-999999999999",
                Some("\"1\""),
                tags(&[])
            )
            .await
            .err(),
        Some(PackageTagError::NotFound)
    );
    assert!(
        f.search
            .get(&f.acme, &id)
            .await
            .map_err(|e| format!("{e:?}"))?
            .tags
            .is_empty()
    );
    f.db.drop().await
}
