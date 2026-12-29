//! The overview use cases over a fake store (REQ-REL-001 to 004).

use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{EventFacts, EventKind, Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::FixedClock,
    projects::{Actor, ActorKind},
    release_overview::*,
    schedule::{SchedulePair, ScheduleScan},
    stage_events::{EventSource, Overview, StageEventItem, StageInfo},
    stage_rules::Requirement,
};

/// 2027-01-04T10:00:00Z.
const TODAY: u64 = 1_799_056_800;
const PROD: &str = "0b6f6a3e-1f6e-4c8b-9a7e-000000000001";

type Fut<'a, T> = std::pin::Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type TestResult = Result<(), Box<dyn std::error::Error>>;

fn id(n: usize) -> String {
    format!("0b6f6a3e-1f6e-4c8b-9a7e-{n:012}")
}

/// What a release has at "prod".
#[derive(Clone, Copy)]
enum At {
    Planned(&'static str),
    Released,
}

#[derive(Default)]
struct Store {
    releases: Vec<(usize, &'static str, At)>,
    upstream: Vec<(usize, usize)>,
    downstream: Vec<(usize, usize)>,
}

impl Store {
    fn events(at: At) -> Vec<StageEventItem> {
        let (kind, planned_date, actual_at) = match at {
            At::Planned(date) => (EventKind::Planned, Some(date.to_owned()), None),
            At::Released => (
                EventKind::Released,
                None,
                Some(UNIX_EPOCH + Duration::from_secs(TODAY - 86_400)),
            ),
        };
        vec![StageEventItem {
            id: id(900),
            service_version_id: id(901),
            project_id: id(902),
            stage_id: PROD.to_owned(),
            kind,
            planned_date,
            actual_at,
            reason: None,
            requirement_at_event: None,
            supersedes: None,
            superseded_by: None,
            source: EventSource::Manual,
            recorded_at: UNIX_EPOCH,
            recorded_by: Actor {
                kind: ActorKind::User,
                id: "u".to_owned(),
                display_name: "U".to_owned(),
            },
        }]
    }

    fn find(&self, version: &str) -> Option<&(usize, &'static str, At)> {
        self.releases.iter().find(|(n, _, _)| id(*n) == version)
    }

    fn row(&self, of: usize, other: usize) -> LinkRow {
        let name = self
            .releases
            .iter()
            .find(|(n, _, _)| *n == other)
            .map_or_else(|| format!("svc-{other:05}"), |r| r.1.to_owned());
        LinkRow {
            of_id: id(of),
            service_version_id: id(other),
            service_id: id(other),
            service_name: name,
            project_id: id(1000),
            project_name: "shop".to_owned(),
            version: "1.0.0".to_owned(),
            archived: false,
            withdrawn: false,
            manual: true,
            sbom: false,
        }
    }
}

impl ReleaseOverviewRepository for Store {
    fn scan<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a ScheduleScan,
    ) -> Fut<'a, Result<Vec<SchedulePair>, ReleaseOverviewError>> {
        Box::pin(async move {
            Ok(self
                .releases
                .iter()
                .map(|&(n, service, at)| SchedulePair {
                    service_version_id: id(n),
                    service_id: id(n),
                    service_name: service.to_owned(),
                    project_id: id(1000),
                    project_name: "shop".to_owned(),
                    version: "1.0.0".to_owned(),
                    archived: false,
                    stage_id: PROD.to_owned(),
                    stage_name: "prod".to_owned(),
                    release_of_record: true,
                    events: Self::events(at).iter().map(facts).collect(),
                })
                .collect())
        })
    }

    fn overviews<'a>(
        &'a self,
        _: &'a TenantId,
        ids: &'a [String],
    ) -> Fut<'a, Result<HashMap<String, Overview>, ReleaseOverviewError>> {
        Box::pin(async move {
            Ok(ids
                .iter()
                .filter_map(|version| {
                    let (_, _, at) = self.find(version)?;
                    let stages = vec![StageInfo {
                        id: PROD.to_owned(),
                        name: "prod".to_owned(),
                        release_of_record: true,
                        requirement: Requirement::Mandatory,
                    }];
                    let events = Self::events(*at);
                    Some((version.clone(), Overview { stages, events }))
                })
                .collect())
        })
    }

    fn heads<'a>(
        &'a self,
        _: &'a TenantId,
        ids: &'a [String],
    ) -> Fut<'a, Result<Vec<ReleaseHead>, ReleaseOverviewError>> {
        Box::pin(async move {
            Ok(ids
                .iter()
                .filter_map(|version| {
                    let (_, service, _) = self.find(version)?;
                    Some(ReleaseHead {
                        service_version_id: version.clone(),
                        service_id: version.clone(),
                        service_name: (*service).to_owned(),
                        project_id: id(1000),
                        project_name: "shop".to_owned(),
                        version: "1.0.0".to_owned(),
                        tags: BTreeMap::new(),
                        withdrawn: false,
                    })
                })
                .collect())
        })
    }

    fn links<'a>(
        &'a self,
        _: &'a TenantId,
        ids: &'a [String],
    ) -> Fut<'a, Result<LinkSet, ReleaseOverviewError>> {
        Box::pin(async move {
            let side = |links: &[(usize, usize)]| {
                links
                    .iter()
                    .filter(|(of, _)| ids.contains(&id(*of)))
                    .map(|&(of, other)| self.row(of, other))
                    .collect()
            };
            Ok(LinkSet {
                upstream: side(&self.upstream),
                downstream: side(&self.downstream),
            })
        })
    }
}

fn facts(item: &StageEventItem) -> EventFacts {
    EventFacts {
        kind: item.kind,
        planned_date: item.planned_date.clone(),
        actual_at: item.actual_at,
        recorded_at: item.recorded_at,
        superseded: false,
    }
}

fn viewer() -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(&id(5))?,
        tenant: TenantName::new("acme")?,
        user_id: "u".to_owned(),
        subject: "s".to_owned(),
        display_name: "U".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
    })
}

fn overview_at(store: Store, now: u64) -> ReleaseOverview {
    ReleaseOverview::new(
        Arc::new(store),
        Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(now))),
    )
}

fn january() -> ReleaseQuery {
    ReleaseQuery::range("2027-01-01", "2027-01-31")
}

fn names(page: &ReleasePage) -> Vec<&str> {
    page.items
        .iter()
        .map(|i| i.head.service_name.as_str())
        .collect()
}

fn mixed() -> Store {
    Store {
        releases: vec![
            (1, "a", At::Planned("2027-01-02")),
            (2, "b", At::Planned("2027-01-03")),
            (3, "c", At::Released),
            (4, "d", At::Planned("2027-01-10")),
            (5, "e", At::Planned("2027-01-11")),
            (6, "f", At::Planned("2027-01-20")),
        ],
        ..Store::default()
    }
}

#[tokio::test]
async fn req_rel_002_the_counts_ignore_the_status_filter() -> TestResult {
    let overview = overview_at(mixed(), TODAY);
    let query = ReleaseQuery {
        status: Some(tracersaurus_domain::ReleaseStatus::Overdue),
        ..january()
    };
    let page = overview
        .list(&viewer()?, query)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(names(&page), ["a", "b"]);
    let counts = ReleaseCounts {
        open: 3,
        overdue: 2,
        due_soon: 1,
        released: 1,
    };
    assert_eq!(page.counts, counts);
    Ok(())
}

#[tokio::test]
async fn req_rel_001_pages_sorts_and_binds_the_cursor() -> TestResult {
    let overview = overview_at(mixed(), TODAY);
    let query = ReleaseQuery {
        sort: ReleaseSort::ServiceName,
        descending: true,
        limit: 4,
        ..january()
    };
    let first = overview
        .list(&viewer()?, query.clone())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(names(&first), ["f", "e", "d", "c"]);
    let after = first.next.ok_or("a second page")?;
    let second = overview
        .list(
            &viewer()?,
            ReleaseQuery {
                after: Some(after.clone()),
                ..query.clone()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(names(&second), ["b", "a"]);
    assert_eq!(second.next, None);
    // Other filters, another order, another day: 400.
    let changed = [
        ReleaseQuery {
            status: Some(tracersaurus_domain::ReleaseStatus::Released),
            ..query.clone()
        },
        ReleaseQuery {
            q: Some("a".to_owned()),
            ..query.clone()
        },
        ReleaseQuery {
            descending: false,
            ..query.clone()
        },
    ];
    for other in changed {
        let other = ReleaseQuery {
            after: Some(after.clone()),
            ..other
        };
        let got = overview.list(&viewer()?, other).await;
        assert_eq!(got.err(), Some(ReleaseOverviewError::BadCursor));
    }
    let tomorrow = overview_at(mixed(), TODAY + 86_400);
    let got = tomorrow
        .list(
            &viewer()?,
            ReleaseQuery {
                after: Some(after),
                ..query
            },
        )
        .await;
    assert_eq!(got.err(), Some(ReleaseOverviewError::BadCursor));
    Ok(())
}

#[tokio::test]
async fn req_rel_001_wrong_ranges_and_too_many_releases_are_refused() -> TestResult {
    let overview = overview_at(mixed(), TODAY);
    for (from, to) in [("2027-01-31", "2027-01-01"), ("2027-01-01", "2028-03-01")] {
        let got = overview
            .list(&viewer()?, ReleaseQuery::range(from, to))
            .await;
        assert!(
            matches!(got, Err(ReleaseOverviewError::Invalid(_))),
            "{from} {to}: {got:?}"
        );
    }
    let many = Store {
        releases: (1..=RELEASES_MAX + 1)
            .map(|n| (n, "a", At::Planned("2027-01-08")))
            .collect(),
        ..Store::default()
    };
    let got = overview_at(many, TODAY).list(&viewer()?, january()).await;
    assert!(
        matches!(got, Err(ReleaseOverviewError::Invalid(_))),
        "{got:?}"
    );
    Ok(())
}

#[tokio::test]
async fn req_rel_004_links_are_cut_at_the_most_and_risks_come_first() -> TestResult {
    // "z" at risk, among 101 dependents of release 1.
    let mut store = Store {
        releases: vec![
            (1, "a", At::Planned("2027-01-08")),
            (2, "m", At::Released),
            (3, "z", At::Planned("2027-01-11")),
        ],
        upstream: vec![(1, 2), (1, 3)],
        ..Store::default()
    };
    store.downstream = (100..=200).map(|n| (1, n)).collect();
    let overview = overview_at(store, TODAY);
    let detail = overview
        .get(&viewer()?, &id(1))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let upstream: Vec<&str> = detail
        .upstream
        .iter()
        .map(|l| l.row.service_name.as_str())
        .collect();
    assert_eq!(upstream, ["z", "m"]);
    assert_eq!(
        detail.release.first_risk.as_ref().map(|l| &l.row.of_id),
        Some(&id(1))
    );
    assert_eq!(detail.downstream.len(), LINKS_MAX);
    assert_eq!(detail.release.downstream_count, LINKS_MAX);
    assert!(detail.release.links_truncated);
    Ok(())
}

#[tokio::test]
async fn req_rel_004_an_unknown_release_is_not_found() -> TestResult {
    let overview = overview_at(mixed(), TODAY);
    for unknown in [id(77), "not-an-id".to_owned()] {
        let got = overview.get(&viewer()?, &unknown).await;
        assert_eq!(got.err(), Some(ReleaseOverviewError::NotFound), "{unknown}");
    }
    Ok(())
}
