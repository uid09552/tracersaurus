//! Use-case tests for service versions (REQ-VER-001, 002, 004, 005), against the in-memory repository.

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::{NewProject, Projects},
    services::{NewService, Services},
    testing::InMemoryProjects,
    versions::{
        VersionError, VersionItem, VersionPatch, VersionPut, VersionQuery, VersionSort, Versions,
    },
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";

#[derive(Default)]
struct Events(Mutex<Vec<AuditEvent>>);

impl AuditLog for Events {
    fn record(&self, event: &AuditEvent) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event.clone());
    }
}

fn context(tenant: &str, name: &str) -> AuthContext {
    AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(tenant).unwrap_or_else(|_| unreachable!()),
        tenant: TenantName::new(name).unwrap_or_else(|_| unreachable!()),
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
    }
}

struct World {
    versions: Versions,
    service: String,
    who: AuthContext,
}

async fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let events = Arc::new(Events::default());
    let projects = Projects::new(store.clone(), clock.clone(), events.clone());
    let services = Services::new(store.clone(), clock.clone(), events.clone());
    let who = context(ACME, "acme");
    let project = projects
        .create(
            &who,
            NewProject {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: None,
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .project
        .id;
    let service = services
        .create(
            &who,
            &project,
            NewService {
                name: "orders".to_owned(),
                description: None,
                purl: None,
                tags: BTreeMap::new(),
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .id;
    World {
        versions: Versions::new(store.clone(), clock, events),
        service,
        who,
    }
}

fn notes(text: &str) -> VersionPut {
    VersionPut {
        release_notes: Some(text.to_owned()),
        tags: None,
    }
}

async fn put(
    w: &World,
    version: &str,
    input: VersionPut,
) -> Result<(VersionItem, bool), VersionError> {
    w.versions
        .put(&w.who, &w.service, version, None, input)
        .await
}

fn query(sort: VersionSort, descending: bool) -> VersionQuery {
    VersionQuery {
        include_archived: false,
        tags: vec![],
        sort,
        descending,
        limit: 50,
        after: None,
    }
}

async fn listed(w: &World, q: VersionQuery) -> Vec<String> {
    w.versions
        .list(&w.who, &w.service, q)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .into_iter()
        .map(|v| v.version)
        .collect()
}

#[tokio::test]
async fn look_alike_versions_are_different_versions() {
    let w = world().await;
    for v in ["1.2", "1.2.0", "v1.2.0"] {
        assert!(
            put(&w, v, VersionPut::default()).await.unwrap().1,
            "{v} is new"
        );
    }
    assert_eq!(
        listed(&w, query(VersionSort::Version, false)).await.len(),
        3
    );
}

#[tokio::test]
async fn putting_the_same_version_twice_updates_it() {
    let w = world().await;
    let (first, created) = put(&w, "3.4.0", notes("First draft")).await.unwrap();
    assert!(created);
    let tags = BTreeMap::from([("commit".to_owned(), "abc123".to_owned())]);
    let (second, created) = put(
        &w,
        "3.4.0",
        VersionPut {
            release_notes: Some("Final".to_owned()),
            tags: Some(tags.clone()),
        },
    )
    .await
    .unwrap();
    assert!(!created);
    assert_eq!(second.id, first.id);
    assert_eq!(second.release_notes.as_deref(), Some("Final"));
    assert_eq!(second.tags, tags);
    assert_eq!(
        listed(&w, query(VersionSort::Version, false)).await,
        ["3.4.0"]
    );
}

#[tokio::test]
async fn the_same_put_twice_gives_the_same_result() {
    let w = world().await;
    let body = VersionPut {
        release_notes: Some("Notes".to_owned()),
        tags: Some(BTreeMap::from([("k".to_owned(), "v".to_owned())])),
    };
    let (once, _) = put(&w, "1.0.0", body.clone()).await.unwrap();
    let (again, created) = put(&w, "1.0.0", body).await.unwrap();
    assert!(!created);
    // Nothing changed: not even the ETag moves.
    assert_eq!(again, once);
}

#[tokio::test]
async fn a_put_changes_only_the_fields_in_the_body() {
    let w = world().await;
    let tags = BTreeMap::from([("k".to_owned(), "v".to_owned())]);
    put(
        &w,
        "1.0.0",
        VersionPut {
            release_notes: Some("Keep".to_owned()),
            tags: Some(tags.clone()),
        },
    )
    .await
    .unwrap();
    let (after, _) = put(
        &w,
        "1.0.0",
        VersionPut {
            release_notes: None,
            tags: Some(BTreeMap::new()),
        },
    )
    .await
    .unwrap();
    assert_eq!(after.release_notes.as_deref(), Some("Keep"));
    assert!(after.tags.is_empty());
}

#[tokio::test]
async fn invalid_version_strings_are_rejected_and_create_nothing() {
    let w = world().await;
    for bad in ["-1.0", "1.0 beta", "1.0/2", &"a".repeat(129), ""] {
        let result = put(&w, bad, VersionPut::default()).await;
        assert!(
            matches!(result, Err(VersionError::Invalid(_))),
            "{bad:?}: {result:?}"
        );
    }
    assert!(
        listed(&w, query(VersionSort::Version, false))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn too_long_notes_and_bad_tags_are_rejected() {
    let w = world().await;
    let long = notes(&"x".repeat(65537));
    assert!(matches!(
        put(&w, "1.0.0", long).await,
        Err(VersionError::Invalid(_))
    ));
    let bad = VersionPut {
        release_notes: None,
        tags: Some(BTreeMap::from([("Bad Key".to_owned(), "v".to_owned())])),
    };
    assert!(matches!(
        put(&w, "1.0.0", bad).await,
        Err(VersionError::Invalid(_))
    ));
}

#[tokio::test]
async fn an_archived_version_is_not_changed_or_restored_by_put() {
    let w = world().await;
    let (v, _) = put(&w, "1.0.0", notes("a")).await.unwrap();
    w.versions
        .update(
            &w.who,
            &v.id,
            Some(&v.etag()),
            VersionPatch {
                archived: Some(true),
                ..VersionPatch::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        put(&w, "1.0.0", notes("b")).await,
        Err(VersionError::Archived)
    );
}

#[tokio::test]
async fn if_match_on_put_is_checked_before_the_archived_rule() {
    let w = world().await;
    let (v, _) = put(&w, "1.0.0", notes("a")).await.unwrap();
    let stale = "\"1\"";
    let result = w
        .versions
        .put(&w.who, &w.service, "1.0.0", Some(stale), notes("b"))
        .await;
    assert_eq!(result, Err(VersionError::PreconditionFailed));
    let ok = w
        .versions
        .put(&w.who, &w.service, "1.0.0", Some(&v.etag()), notes("b"))
        .await;
    assert!(ok.is_ok());
    let bad = w
        .versions
        .put(&w.who, &w.service, "1.0.0", Some("*"), notes("b"))
        .await;
    assert_eq!(bad, Err(VersionError::BadIfMatch));
    let missing = w
        .versions
        .put(&w.who, &w.service, "9.9.9", Some(&v.etag()), notes("b"))
        .await;
    assert_eq!(missing, Err(VersionError::PreconditionFailed));
}

#[tokio::test]
async fn put_on_an_unknown_service_is_not_found() {
    let w = world().await;
    let unknown = "20000000-0000-4000-8000-0000000000ff";
    let result = w
        .versions
        .put(&w.who, unknown, "1.0.0", None, VersionPut::default())
        .await;
    assert_eq!(result, Err(VersionError::NotFound));
    let bad_id = w
        .versions
        .put(&w.who, "nope", "1.0.0", None, VersionPut::default())
        .await;
    assert_eq!(bad_id, Err(VersionError::NotFound));
}

#[tokio::test]
async fn another_tenant_sees_nothing() {
    let w = world().await;
    let (v, _) = put(&w, "1.0.0", notes("a")).await.unwrap();
    let other = context(OTHER, "other");
    assert_eq!(
        w.versions.get(&other, &v.id).await,
        Err(VersionError::NotFound)
    );
    let put_other = w
        .versions
        .put(&other, &w.service, "1.0.0", None, notes("x"))
        .await;
    assert_eq!(put_other, Err(VersionError::NotFound));
    let list_other = w
        .versions
        .list(&other, &w.service, query(VersionSort::Version, false))
        .await;
    assert_eq!(list_other, Err(VersionError::NotFound));
    let patch = VersionPatch {
        release_notes: Some("x".to_owned()),
        ..VersionPatch::default()
    };
    assert_eq!(
        w.versions
            .update(&other, &v.id, Some(&v.etag()), patch)
            .await,
        Err(VersionError::NotFound)
    );
}

#[tokio::test]
async fn update_checks_in_the_promised_order() {
    let w = world().await;
    let (v, _) = put(&w, "1.0.0", notes("a")).await.unwrap();
    let patch = || VersionPatch {
        release_notes: Some("b".to_owned()),
        ..VersionPatch::default()
    };
    assert_eq!(
        w.versions.update(&w.who, &v.id, None, patch()).await,
        Err(VersionError::PreconditionRequired)
    );
    assert_eq!(
        w.versions
            .update(&w.who, &v.id, Some("W/\"1\""), patch())
            .await,
        Err(VersionError::BadIfMatch)
    );
    assert_eq!(
        w.versions
            .update(&w.who, &v.id, Some("\"1\""), patch())
            .await,
        Err(VersionError::PreconditionFailed)
    );
    let empty = w
        .versions
        .update(&w.who, &v.id, Some(&v.etag()), VersionPatch::default())
        .await;
    assert!(matches!(empty, Err(VersionError::Invalid(_))));
    let updated = w
        .versions
        .update(&w.who, &v.id, Some(&v.etag()), patch())
        .await
        .unwrap();
    assert_eq!(updated.release_notes.as_deref(), Some("b"));
    assert_ne!(updated.etag(), v.etag());
}

#[tokio::test]
async fn archived_versions_are_hidden_unless_asked_for_and_can_be_restored() {
    let w = world().await;
    let (v, _) = put(&w, "1.0.0", notes("a")).await.unwrap();
    put(&w, "2.0.0", notes("a")).await.unwrap();
    let archived = w
        .versions
        .update(
            &w.who,
            &v.id,
            Some(&v.etag()),
            VersionPatch {
                archived: Some(true),
                ..VersionPatch::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        listed(&w, query(VersionSort::Version, false)).await,
        ["2.0.0"]
    );
    let all = VersionQuery {
        include_archived: true,
        ..query(VersionSort::Version, false)
    };
    assert_eq!(listed(&w, all).await, ["1.0.0", "2.0.0"]);
    let restored = w
        .versions
        .update(
            &w.who,
            &v.id,
            Some(&archived.etag()),
            VersionPatch {
                archived: Some(false),
                ..VersionPatch::default()
            },
        )
        .await
        .unwrap();
    assert!(!restored.archived);
}

#[tokio::test]
async fn versions_are_sorted_by_the_documented_order() {
    let w = world().await;
    for v in ["1.10.0", "1.9.0", "main", "nightly", "1.10.0-rc.1"] {
        put(&w, v, VersionPut::default()).await.unwrap();
    }
    assert_eq!(
        listed(&w, query(VersionSort::Version, false)).await,
        ["1.9.0", "1.10.0-rc.1", "1.10.0", "main", "nightly"]
    );
    assert_eq!(
        listed(&w, query(VersionSort::Version, true)).await,
        ["1.10.0", "1.10.0-rc.1", "1.9.0", "nightly", "main"]
    );
}

#[tokio::test]
async fn pages_follow_the_cursor_in_both_directions() {
    let w = world().await;
    for v in ["1.10.0", "1.9.0", "main", "nightly", "1.10.0-rc.1"] {
        put(&w, v, VersionPut::default()).await.unwrap();
    }
    for descending in [false, true] {
        let mut seen = Vec::new();
        let mut after = None;
        loop {
            let q = VersionQuery {
                limit: 2,
                after: after.clone(),
                ..query(VersionSort::Version, descending)
            };
            let rows = w.versions.list(&w.who, &w.service, q).await.unwrap();
            seen.extend(rows.iter().take(2).map(|v| v.version.clone()));
            if rows.len() <= 2 {
                break;
            }
            let last = &rows[1];
            after = Some((last.sort_key(VersionSort::Version), last.id.clone()));
        }
        let expected = listed(&w, query(VersionSort::Version, descending)).await;
        assert_eq!(seen, expected, "descending={descending}");
    }
}

#[tokio::test]
async fn tag_filters_and_cursors_are_checked() {
    let w = world().await;
    let tags = BTreeMap::from([("env".to_owned(), "ci".to_owned())]);
    put(
        &w,
        "1.0.0",
        VersionPut {
            release_notes: None,
            tags: Some(tags),
        },
    )
    .await
    .unwrap();
    put(&w, "2.0.0", VersionPut::default()).await.unwrap();
    let with = VersionQuery {
        tags: vec!["env:ci".to_owned()],
        ..query(VersionSort::Version, false)
    };
    assert_eq!(listed(&w, with).await, ["1.0.0"]);
    let bad = VersionQuery {
        tags: vec!["Bad Key".to_owned()],
        ..query(VersionSort::Version, false)
    };
    assert!(matches!(
        w.versions.list(&w.who, &w.service, bad).await,
        Err(VersionError::Invalid(_))
    ));
    let cursor = VersionQuery {
        after: Some(("x".to_owned(), w.service.clone())),
        ..query(VersionSort::Version, false)
    };
    assert_eq!(
        w.versions.list(&w.who, &w.service, cursor).await,
        Err(VersionError::BadCursor)
    );
}
