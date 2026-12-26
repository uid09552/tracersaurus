//! Registering a release in one call (REQ-VER-009 to 011): project, service,
//! version and optionally a stage with its date. A missing service or version
//! is created.
//!
//! The project and the stage are found first, so every problem is reported at
//! once. The rest is one step of the repository: what is archived, and what the
//! stage already holds, is decided there under the lock of the version.

use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tracersaurus_domain::{
    EventKind, FieldProblem, StageState, TenantId, VersionString, check_name, derive_status,
    is_date, parse_rfc3339, sort_key, truncate_to_micros, utc_date,
};

use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::Actor,
    quotas::{QuotaError, QuotaExceeded, Quotas, Resource},
    services::ServiceRecord,
    stage_events::{NewRow, StageEventItem, source_of},
    versions::{VersionChange, VersionItem, VersionPatch, VersionRecord, change_time, check_body},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Two callers can create the service and then the version before this one: each
/// costs an attempt, and the next one finds both.
const ATTEMPTS: usize = 4;

/// What a caller sends. Only the first three are needed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NewRelease {
    /// Name or ID.
    pub project: String,
    pub service: String,
    pub version: String,
    /// Name in any case, or ID.
    pub stage: Option<String>,
    pub date: Option<String>,
    pub kind: Option<String>,
    pub release_notes: Option<String>,
    pub tags: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReleaseError {
    /// Rules are broken; lists every field (422). `allowed` holds the names of
    /// the active stages when the stage is unknown.
    Invalid {
        problems: Vec<FieldProblem>,
        allowed: Vec<String>,
    },
    /// The stage is released already, at this time (409, `stage-already-released`).
    AlreadyReleased(SystemTime),
    /// The version is archived (409, `version-archived`).
    VersionArchived,
    /// Another conflict with what is stored (409).
    Conflict(String),
    /// Another caller created the same service or version first. Tried again.
    Raced,
    Quota(QuotaExceeded),
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

/// The project a release goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    pub project_id: String,
    pub archived: bool,
    /// ID and name of the active stages, in order.
    pub stages: Vec<(String, String)>,
    /// Whether the project has the service, archived or not.
    pub has_service: bool,
}

/// The stage part of a release, after the rules were checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageRecord {
    pub stage_id: String,
    pub step: Step,
    pub actor: Actor,
    pub source: crate::stage_events::EventSource,
    pub at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The date as sent, and its time if it is an earlier day than today.
    Released {
        date: Option<String>,
        time: Option<SystemTime>,
    },
    Planned {
        date: String,
    },
}

/// Everything to store in one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseRecord {
    /// Used if the project does not have the service.
    pub service: ServiceRecord,
    /// Used if the service does not have the version; `service_id` is empty.
    pub version: VersionRecord,
    /// What changes on a version that exists.
    pub patch: VersionPatch,
    pub stage: Option<StageRecord>,
}

impl ReleaseRecord {
    /// The change to a stored version, or `None` if it already is as sent.
    pub fn change_to(&self, current: &VersionItem) -> Option<VersionChange> {
        let notes = &self.patch.release_notes;
        let tags = &self.patch.tags;
        let same = notes
            .as_ref()
            .is_none_or(|n| current.release_notes.as_ref() == Some(n))
            && tags.as_ref().is_none_or(|t| *t == current.tags);
        (!same).then(|| VersionChange {
            patch: self.patch.clone(),
            actor: self.version.actor.clone(),
            at: change_time(self.version.at, current),
        })
    }
}

impl StageRecord {
    /// What to append to the history (REQ-VER-011), or `None` if there is
    /// nothing new. `events` are those of the stage; `last` is the newest time
    /// in the history of the version, which stays strictly ordered.
    pub fn decide(
        &self,
        project_id: &str,
        events: &[StageEventItem],
        last: Option<SystemTime>,
    ) -> Result<Option<NewRow>, ReleaseError> {
        let facts: Vec<_> = events.iter().map(StageEventItem::facts).collect();
        let now = derive_status(&facts);
        let recorded_at = last.map_or(self.at, |l| self.at.max(l + Duration::from_micros(1)));
        let (kind, planned_date, actual_at) = match (&self.step, now.state) {
            (Step::Released { date, time }, StageState::Released) => {
                // The date of any release of the stage repeats that call.
                let repeated = date.as_ref().is_some_and(|date| {
                    facts.iter().any(|e| {
                        e.kind == EventKind::Released
                            && !e.superseded
                            && e.actual_at.is_some_and(|at| utc_date(at) == *date)
                    })
                });
                if repeated {
                    return Ok(None);
                }
                let stands = now.actual_at.unwrap_or(recorded_at);
                match (now.rolled_back_at, date, time) {
                    (None, None, _) => return Ok(None),
                    // Rolled back: without a date, or with today's, it is released
                    // now; never before the rollback, whatever the clocks say.
                    (Some(back), _, None) => {
                        (EventKind::Released, None, Some(recorded_at.max(back)))
                    }
                    (Some(back), _, Some(time)) if *time > back => {
                        (EventKind::Released, None, Some(*time))
                    }
                    _ => return Err(ReleaseError::AlreadyReleased(stands)),
                }
            }
            (Step::Planned { .. }, StageState::Released) => return Ok(None),
            (Step::Planned { .. }, StageState::Skipped) => {
                return Err(ReleaseError::Conflict(
                    "the stage is skipped for this version and cannot be planned".to_owned(),
                ));
            }
            (Step::Planned { date }, StageState::Planned)
                if now.planned_date.as_ref() == Some(date) =>
            {
                return Ok(None);
            }
            (Step::Planned { date }, _) => (EventKind::Planned, Some(date.clone()), None),
            (Step::Released { time, .. }, _) => {
                (EventKind::Released, None, Some(time.unwrap_or(recorded_at)))
            }
        };
        Ok(Some(NewRow {
            project_id: project_id.to_owned(),
            kind,
            planned_date,
            actual_at,
            reason: None,
            requirement_at_event: None,
            supersedes: None,
            source: self.source,
            recorded_at,
            recorded_by: self.actor.clone(),
            request: format!("{:?}", (&self.stage_id, &self.step)),
        }))
    }
}

/// The key an event of this call is stored with. Times are unique within the
/// history of a version, so it never matches an earlier event: what a repeated
/// call means is decided by [`StageRecord::decide`], not by a key.
pub fn event_key(row: &NewRow) -> String {
    format!(
        "release-{}",
        tracersaurus_domain::unix_micros(row.recorded_at)
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stored {
    pub version: VersionItem,
    pub service_created: bool,
    pub version_created: bool,
    pub version_changed: bool,
    /// The ID of the event, if one was recorded.
    pub event_id: Option<String>,
}

/// Where releases are kept. Every call is for one tenant; a project of another
/// tenant is never found, by name or by ID.
pub trait ReleaseRepository: Send + Sync {
    /// The project with this ID or else this name.
    fn place<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
        service: &'a str,
    ) -> Fut<'a, Result<Option<Place>, ReleaseError>>;

    /// Stores all of it or, on an error, nothing. An archived service or version
    /// is refused, and so is what [`StageRecord::decide`] refuses.
    fn store<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ReleaseRecord,
    ) -> Fut<'a, Result<Stored, ReleaseError>>;
}

/// The refusal of an archived project or service.
pub fn archived(what: &str) -> ReleaseError {
    ReleaseError::Conflict(format!("the {what} is archived; restore it first"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    pub version: VersionItem,
    /// Whether the call created the version.
    pub created: bool,
}

/// The use case.
pub struct Releases {
    repository: Arc<dyn ReleaseRepository>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
    quotas: Option<Arc<Quotas>>,
}

fn problem(pointer: &str, message: impl Into<String>) -> FieldProblem {
    FieldProblem {
        pointer: pointer.to_owned(),
        message: message.into(),
    }
}

/// `date` and `kind`: the step, if both are right. Without a stage there is none.
fn check_step(input: &NewRelease, today: &str, problems: &mut Vec<FieldProblem>) -> Option<Step> {
    let before = problems.len();
    if input.stage.is_none() {
        if input.date.is_some() {
            problems.push(problem("/date", "needs a stage"));
        }
        if input.kind.is_some() {
            problems.push(problem("/kind", "needs a stage"));
        }
    }
    let kind = match input.kind.as_deref() {
        None | Some("released") => Some(EventKind::Released),
        Some("planned") => Some(EventKind::Planned),
        Some(_) => {
            problems.push(problem("/kind", "must be released or planned"));
            None
        }
    };
    let midnight = |date: &String| {
        is_date(date)
            .then(|| parse_rfc3339(&format!("{date}T00:00:00Z")))
            .flatten()
    };
    let time = input.date.as_ref().map(midnight);
    if time == Some(None) {
        problems.push(problem("/date", "must be a date, YYYY-MM-DD"));
    }
    if problems.len() > before || input.stage.is_none() {
        return None;
    }
    match (kind?, input.date.clone()) {
        (EventKind::Planned, Some(date)) => Some(Step::Planned { date }),
        (EventKind::Planned, None) => {
            problems.push(problem("/date", "a plan needs a date"));
            None
        }
        (_, Some(date)) if date.as_str() > today => {
            problems.push(problem(
                "/date",
                format!("is after today, {today} (UTC); send kind \"planned\" to plan it"),
            ));
            None
        }
        (_, date) => {
            let earlier = date.as_deref().is_some_and(|d| d < today);
            Some(Step::Released {
                time: time.flatten().filter(|_| earlier),
                date,
            })
        }
    }
}

impl Releases {
    pub fn new(
        repository: Arc<dyn ReleaseRepository>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            repository,
            clock,
            audit,
            quotas: None,
        }
    }

    /// Limits how many services a tenant can create.
    #[must_use]
    pub fn with_quotas(mut self, quotas: Arc<Quotas>) -> Self {
        self.quotas = Some(quotas);
        self
    }

    fn audited(&self, context: &AuthContext, resource: &str, id: &str) {
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some(resource.to_owned()),
            resource_id: Some(id.to_owned()),
        });
    }

    pub async fn register(
        &self,
        context: &AuthContext,
        input: NewRelease,
    ) -> Result<Registered, ReleaseError> {
        let now = truncate_to_micros(self.clock.now());
        let mut problems = Vec::new();
        problems.extend(check_name("/service", &input.service));
        // The database cannot hold it in a text.
        if input.service.contains('\0') {
            problems.push(problem("/service", "must not contain a NUL character"));
        }
        if let Err(e) = VersionString::new(&input.version) {
            problems.push(problem("/version", e.to_string()));
        }
        problems.extend(check_body(
            input.release_notes.as_deref(),
            input.tags.as_ref(),
        ));
        let step = check_step(&input, &utc_date(now), &mut problems);

        let place = if input.project.contains('\0') || input.service.contains('\0') {
            None
        } else {
            self.repository
                .place(&context.tenant_id, &input.project, &input.service)
                .await?
        };
        let mut allowed = Vec::new();
        let mut stage_id = None;
        match (&place, &input.stage) {
            (None, _) if input.service.contains('\0') && !input.project.contains('\0') => {}
            (None, _) => problems.push(problem("/project", "no such project")),
            (Some(place), Some(wanted)) => {
                stage_id = find_stage(&place.stages, wanted);
                if stage_id.is_none() {
                    allowed = place.stages.iter().map(|(_, name)| name.clone()).collect();
                    problems.push(problem(
                        "/stage",
                        "not an active stage of the project; `allowed` lists them",
                    ));
                }
            }
            (Some(_), None) => {}
        }
        let place = match place {
            Some(place) if problems.is_empty() => place,
            _ => return Err(ReleaseError::Invalid { problems, allowed }),
        };
        if place.archived {
            return Err(archived("project"));
        }
        if let Some(quotas) = &self.quotas
            && !place.has_service
        {
            quotas
                .check(context, Resource::Services, 1)
                .await
                .map_err(|e| match e {
                    QuotaError::Exceeded(exceeded) => ReleaseError::Quota(exceeded),
                    QuotaError::Unavailable => ReleaseError::Unavailable,
                })?;
        }
        let actor = Actor::of(context);
        let record = ReleaseRecord {
            service: ServiceRecord {
                project_id: place.project_id,
                name: input.service,
                description: None,
                purl: None,
                tags: BTreeMap::new(),
                version_rule: None,
                actor: actor.clone(),
                at: now,
            },
            version: VersionRecord {
                service_id: String::new(),
                sort: sort_key(&input.version),
                version: input.version,
                release_notes: input.release_notes.clone(),
                tags: input.tags.clone().unwrap_or_default(),
                actor: actor.clone(),
                at: now,
            },
            patch: VersionPatch {
                release_notes: input.release_notes,
                tags: input.tags,
                archived: None,
            },
            stage: stage_id.zip(step).map(|(stage_id, step)| StageRecord {
                stage_id,
                step,
                actor,
                source: source_of(context),
                at: now,
            }),
        };
        let stored = self.store(context, &record).await?;
        if stored.service_created {
            self.audited(context, "service", &stored.version.service_id);
        }
        if stored.version_created || stored.version_changed {
            self.audited(context, "service_version", &stored.version.id);
        }
        if let Some(id) = &stored.event_id {
            self.audited(context, "stage_event", id);
        }
        Ok(Registered {
            version: stored.version,
            created: stored.version_created,
        })
    }

    async fn store(
        &self,
        context: &AuthContext,
        record: &ReleaseRecord,
    ) -> Result<Stored, ReleaseError> {
        for _ in 0..ATTEMPTS {
            let stored = self
                .repository
                .store(&context.tenant_id, record.clone())
                .await;
            if stored != Err(ReleaseError::Raced) {
                return stored;
            }
        }
        Err(ReleaseError::Conflict(
            "the release was changed at the same time; retry".to_owned(),
        ))
    }
}

/// An ID wins over a name. Names of active stages differ by more than case.
fn find_stage(stages: &[(String, String)], wanted: &str) -> Option<String> {
    let lower = wanted.to_lowercase();
    stages
        .iter()
        .find(|(id, _)| *id == lower)
        .or_else(|| stages.iter().find(|(_, name)| name.to_lowercase() == lower))
        .map(|(id, _)| id.clone())
}
