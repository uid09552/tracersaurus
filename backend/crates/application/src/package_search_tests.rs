//! Use-case tests for package search (task T8.1): what is checked before the
//! store is asked.

use std::sync::{Arc, Mutex};

use tracersaurus_domain::{Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    package_search::{
        PackageQuery, PackageSearch, PackageSearchRepository, PackageSort, PackageView, PurlMatch,
        SearchError, TagKeyQuery, TagKeyUsage,
    },
};

type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// Remembers the last query it was asked.
#[derive(Default)]
struct Spy(Mutex<Option<PackageQuery>>);

impl PackageSearchRepository for Spy {
    fn search<'a>(
        &'a self,
        _: &'a TenantId,
        query: &'a PackageQuery,
    ) -> Fut<'a, Result<Vec<PackageView>, SearchError>> {
        Box::pin(async move {
            *self.0.lock().map_err(|_| SearchError::Unavailable)? = Some(query.clone());
            Ok(vec![])
        })
    }

    fn get<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a str,
    ) -> Fut<'a, Result<Option<PackageView>, SearchError>> {
        Box::pin(async { Ok(None) })
    }

    fn tag_keys<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a TagKeyQuery,
    ) -> Fut<'a, Result<Vec<TagKeyUsage>, SearchError>> {
        Box::pin(async { Ok(vec![]) })
    }
}

fn context() -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new("0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f")?,
        tenant: TenantName::new("acme")?,
        user_id: "u-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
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

fn pointers(error: Option<SearchError>) -> Vec<String> {
    match error {
        Some(SearchError::Invalid(problems)) => problems.into_iter().map(|p| p.pointer).collect(),
        _ => vec![],
    }
}

#[tokio::test]
async fn a_purl_with_a_version_is_exact_and_one_without_matches_every_version()
-> Result<(), Box<dyn std::error::Error>> {
    let spy = Arc::new(Spy::default());
    let search = PackageSearch::new(spy.clone());
    let who = context()?;
    for (purl, expected) in [
        (
            "pkg:NPM/lodash@4.17.21?x=1",
            PurlMatch::Exact("pkg:npm/lodash@4.17.21".to_owned()),
        ),
        (
            "pkg:npm/lodash",
            PurlMatch::AllVersions("pkg:npm/lodash".to_owned()),
        ),
    ] {
        search
            .search(
                &who,
                PackageQuery {
                    purl: Some(purl.to_owned()),
                    ..query()
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        let seen = spy
            .0
            .lock()
            .map_err(|_| "lock")?
            .clone()
            .ok_or("no query")?;
        assert_eq!(seen.purl_match, Some(expected));
    }
    Ok(())
}

#[tokio::test]
async fn broken_parameters_name_themselves_and_never_reach_the_store()
-> Result<(), Box<dyn std::error::Error>> {
    let spy = Arc::new(Spy::default());
    let search = PackageSearch::new(spy.clone());
    let who = context()?;
    let many: Vec<String> = (0..11).map(|n| format!("k{n}")).collect();
    for (bad, pointer) in [
        (
            PackageQuery {
                purl: Some("pkg:pypi/team/requests@1".to_owned()),
                ..query()
            },
            "#/query/purl",
        ),
        (
            PackageQuery {
                purl: Some("nope".to_owned()),
                ..query()
            },
            "#/query/purl",
        ),
        (
            PackageQuery {
                tags: many,
                ..query()
            },
            "#/query/tag",
        ),
        (
            PackageQuery {
                tags: vec!["Bad Key".to_owned()],
                ..query()
            },
            "#/query/tag",
        ),
        (
            PackageQuery {
                q: Some("x".repeat(201)),
                ..query()
            },
            "#/query/q",
        ),
        (
            PackageQuery {
                kind: Some("x".repeat(33)),
                ..query()
            },
            "#/query/type",
        ),
    ] {
        let error = search.search(&who, bad).await.err();
        assert_eq!(pointers(error), [pointer]);
    }
    let cursor = search
        .search(
            &who,
            PackageQuery {
                after: Some(("a".to_owned(), "b".to_owned(), "nope".to_owned())),
                ..query()
            },
        )
        .await
        .err();
    assert_eq!(cursor, Some(SearchError::BadCursor));
    assert!(spy.0.lock().map_err(|_| "lock")?.is_none());
    Ok(())
}

#[tokio::test]
async fn get_and_tag_keys_check_their_input() -> Result<(), Box<dyn std::error::Error>> {
    let search = PackageSearch::new(Arc::new(Spy::default()));
    let who = context()?;
    assert_eq!(
        search.get(&who, "nope").await.err(),
        Some(SearchError::NotFound)
    );
    assert_eq!(
        search
            .get(&who, "11111111-1111-4111-8111-111111111111")
            .await
            .err(),
        Some(SearchError::NotFound)
    );
    let long = TagKeyQuery {
        scope: None,
        q: Some("x".repeat(64)),
        limit: 50,
        after: None,
    };
    assert_eq!(
        pointers(search.tag_keys(&who, long).await.err()),
        ["#/query/q"]
    );
    Ok(())
}
