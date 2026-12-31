//! Test doubles for the ports, shared by the tests of this crate and the
//! adapters. Not used by the service itself.

use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::SystemTime,
};

use tracersaurus_domain::{TenantId, published_at};

use crate::api_keys::{
    ApiKeyError, ApiKeyItem, ApiKeyRepository, KeyGenerator, KeyOwner, KeyRecord,
};
use crate::projects::{
    CreatedProject, LabelUsage, Project, ProjectChange, ProjectError, ProjectQuery, ProjectRecord,
    ProjectRepository, SortField, Stage,
};
use crate::read_only::{ArchivedProjects, Owner, Unreachable};
use crate::release_overview::{
    LINKS_MAX, LinkRow, LinkSet, ReleaseHead, ReleaseOverviewError, ReleaseOverviewRepository,
};
use crate::releases::{
    Place, ReleaseError, ReleaseRecord, ReleaseRepository, Stored, archived, event_key,
};
use crate::schedule::{ScheduleError, SchedulePair, ScheduleRepository, ScheduleScan};
use crate::services::{
    ServiceChange, ServiceError, ServiceItem, ServiceQuery, ServiceRecord, ServiceRepository,
};
use crate::stage_events::{
    Decider, Decision, Overview, Recorded, Snapshot, StageEventError, StageEventItem,
    StageEventRepository, StageInfo,
};
use crate::stage_rules::{Requirement, RuleInput, RulesState, StageRuleError, StageRuleRepository};
use crate::stages::{
    StageChange, StageError, StageItem, StageRepository, check_create, check_reorder, check_update,
    in_order,
};
use crate::staging_board::{
    BoardData, BoardError, BoardEvent, BoardQuery, BoardService, BoardVersion,
    StagingBoardRepository,
};
use crate::trains::{
    MemberOutcome, MilestoneItem, MilestoneRecord, TimelineQuery, TimelineRow, TrainChange,
    TrainError, TrainItem, TrainLookup, TrainQuery, TrainRecord, TrainRepository, TrainSort,
    windows,
};
use crate::versions::{
    Lookup, VersionChange, VersionError, VersionItem, VersionQuery, VersionRecord,
    VersionRepository, VersionSort, change_time, rule_problem,
};

use tracersaurus_domain::{DeliveryFailure, EventKind, WebhookEventType};

use crate::webhooks::{
    DeliveryItem, DeliveryState, WAITING_DELIVERIES_MAX, WEBHOOKS_PER_PROJECT_MAX, WebhookChange,
    WebhookError, WebhookItem, WebhookRecord, WebhookRepository,
};

type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// (tenant, version, key) to the request and the event ID.
type KeyStore = HashMap<(String, String, String), (String, String)>;

/// Projects in memory, tenant-scoped like the database: another tenant's
/// project is never found, by name or by ID.
#[derive(Default)]
pub struct InMemoryProjects {
    rows: Mutex<Vec<(String, Project)>>,
    stages: Mutex<HashMap<String, Vec<StageItem>>>,
    services: Mutex<Vec<(String, ServiceItem)>>,
    versions: Mutex<Vec<(String, VersionItem)>>,
    /// Per service: the counter and the stored rules.
    rules: Mutex<HashMap<String, (i64, Vec<RuleInput>)>>,
    /// Stage events, append-only, with the tenant.
    events: Mutex<Vec<(String, StageEventItem)>>,
    /// Idempotency keys: (tenant, version, key) to the request and the event.
    keys: Mutex<KeyStore>,
    trains: Mutex<Vec<(String, TrainItem)>>,
    /// (tenant, train, service version, service)
    members: Mutex<Vec<(String, String, String, String)>>,
    milestones: Mutex<Vec<(String, MilestoneItem)>>,
    api_keys: Mutex<Vec<StoredKey>>,
    key_owners: Mutex<Vec<KeyOwner>>,
    /// Webhooks with their tenant and address.
    webhooks: Mutex<Vec<(String, WebhookItem, String)>>,
    /// Deliveries with their tenant and webhook.
    deliveries: Mutex<Vec<(String, String, DeliveryItem)>>,
    /// Calls that read one version, or the stage history of one.
    single_reads: AtomicUsize,
    /// Direct links for the releases overview.
    links: Mutex<Vec<TestLink>>,
}

/// (tenant, from version, to version, by hand, by SBOM)
type TestLink = (String, String, String, bool, bool);

impl InMemoryProjects {
    /// Makes `from` depend on `to`, as the releases overview reads it.
    pub fn link(&self, tenant: &TenantId, from: &str, to: &str, manual: bool, sbom: bool) {
        lock(&self.links).push((
            tenant.as_str().to_owned(),
            from.to_owned(),
            to.to_owned(),
            manual,
            sbom,
        ));
    }

    fn release_head(&self, tenant: &str, id: &str) -> Option<ReleaseHead> {
        let version = lock(&self.versions)
            .iter()
            .find(|(t, v)| t == tenant && v.id == id)
            .map(|(_, v)| v.clone())?;
        let service = lock(&self.services)
            .iter()
            .find(|(t, s)| t == tenant && s.id == version.service_id)
            .map(|(_, s)| s.clone())?;
        let project = lock(&self.rows)
            .iter()
            .find(|(t, p)| t == tenant && p.id == version.project_id)
            .map(|(_, p)| p.clone())?;
        Some(ReleaseHead {
            service_version_id: version.id,
            service_id: service.id,
            service_name: service.name,
            project_id: project.id,
            project_name: project.name,
            version: version.version,
            tags: version.tags,
            withdrawn: version.archived || service.archived || project.archived,
        })
    }

    /// The linked versions of one release and side, the first by name.
    fn linked(&self, tenant: &str, of_id: &str, upstream: bool) -> Vec<LinkRow> {
        let found: Vec<(String, bool, bool)> = lock(&self.links)
            .iter()
            .filter(|(t, from, to, _, _)| t == tenant && if upstream { from } else { to } == of_id)
            .map(|(_, from, to, manual, sbom)| {
                let other = if upstream { to } else { from };
                (other.clone(), *manual, *sbom)
            })
            .collect();
        let mut rows: Vec<LinkRow> = found
            .into_iter()
            .filter_map(|(other, manual, sbom)| {
                let head = self.release_head(tenant, &other)?;
                let archived = lock(&self.versions)
                    .iter()
                    .any(|(_, v)| v.id == other && v.archived);
                (upstream || !head.withdrawn).then_some(LinkRow {
                    of_id: of_id.to_owned(),
                    service_version_id: other,
                    service_id: head.service_id,
                    service_name: head.service_name,
                    project_id: head.project_id,
                    project_name: head.project_name,
                    version: head.version,
                    archived,
                    withdrawn: head.withdrawn,
                    manual,
                    sbom,
                })
            })
            .collect();
        rows.sort_by(|a, b| {
            (&a.service_name, &a.project_name, &a.version).cmp(&(
                &b.service_name,
                &b.project_name,
                &b.version,
            ))
        });
        rows.truncate(LINKS_MAX + 1);
        rows
    }

    fn overview_of(
        &self,
        tenant: &TenantId,
        service_version_id: &str,
    ) -> Result<Option<Overview>, StageEventError> {
        let Some(version) = lock(&self.versions)
            .iter()
            .find(|(t, v)| t == tenant.as_str() && v.id == service_version_id)
            .map(|(_, v)| v.clone())
        else {
            return Ok(None);
        };
        let stages = lock(&self.stages)
            .get(&version.project_id)
            .cloned()
            .unwrap_or_default();
        let stages = crate::stages::in_order(&stages, false)
            .into_iter()
            .map(|s| StageInfo {
                requirement: self.requirement_of(&version.service_id, &s.id),
                id: s.id,
                name: s.name,
                release_of_record: s.release_of_record,
            })
            .collect();
        Ok(Some(Overview {
            stages,
            events: self.events_of(tenant.as_str(), service_version_id),
        }))
    }

    /// How many versions or stage histories were read one by one.
    pub fn single_reads(&self) -> usize {
        self.single_reads.load(Ordering::SeqCst)
    }

    /// The service with its newest non-archived version, as the database computes it.
    fn with_latest(&self, mut service: ServiceItem) -> ServiceItem {
        let names: Vec<String> = lock(&self.versions)
            .iter()
            .filter(|(_, v)| v.service_id == service.id && !v.archived)
            .map(|(_, v)| v.version.clone())
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        service.latest_version = tracersaurus_domain::latest_version(&names).map(str::to_owned);
        service
    }

    /// The stages of a project, in order.
    pub fn stages_of(&self, project_id: &str) -> Vec<Stage> {
        let all = self
            .stages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut items: Vec<&StageItem> = all
            .get(project_id)
            .map(|v| v.iter().filter(|s| !s.archived).collect())
            .unwrap_or_default();
        items.sort_by_key(|s| s.position);
        items
            .into_iter()
            .map(|s| Stage {
                id: s.id.clone(),
                name: s.name.clone(),
                position: s.position,
                release_of_record: s.release_of_record,
            })
            .collect()
    }
}

impl ProjectRepository for InMemoryProjects {
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ProjectRecord,
    ) -> Fut<'a, Result<CreatedProject, ProjectError>> {
        Box::pin(async move {
            let mut rows = self
                .rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if rows
                .iter()
                .any(|(t, p)| t == tenant.as_str() && p.name == record.name)
            {
                return Err(ProjectError::Conflict);
            }
            let id = format!("00000000-0000-4000-8000-{:012x}", rows.len() + 1);
            let project = Project {
                id: id.clone(),
                name: record.name,
                description: record.description,
                labels: record.labels,
                archived: false,
                created_at: record.at,
                created_by: record.actor.clone(),
                updated_at: None,
            };
            let last = record.stages.len().saturating_sub(1);
            let items: Vec<StageItem> = record
                .stages
                .iter()
                .enumerate()
                .map(|(i, name)| StageItem {
                    id: format!("10000000-0000-4000-8000-{:012x}", rows.len() * 100 + i),
                    project_id: id.clone(),
                    name: name.clone(),
                    position: i32::try_from(i).unwrap_or(i32::MAX),
                    release_of_record: i == last,
                    archived: false,
                    created_at: record.at,
                    created_by: record.actor.clone(),
                    updated_at: None,
                })
                .collect();
            let stages: Vec<Stage> = items
                .iter()
                .map(|s| Stage {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    position: s.position,
                    release_of_record: s.release_of_record,
                })
                .collect();
            rows.push((tenant.to_string(), project.clone()));
            self.stages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(id, items);
            Ok(CreatedProject { project, stages })
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<Project>, ProjectError>> {
        Box::pin(async move {
            let rows = self
                .rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Ok(rows
                .iter()
                .find(|(t, p)| t == tenant.as_str() && p.id == id)
                .map(|(_, p)| p.clone()))
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a ProjectQuery,
    ) -> Fut<'a, Result<Vec<Project>, ProjectError>> {
        Box::pin(async move {
            let rows = self
                .rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let needle = query.q.as_deref().map(str::to_lowercase);
            let key = |p: &Project| -> (String, i64, String) {
                match query.sort {
                    SortField::Name => (p.name.clone(), 0, p.id.clone()),
                    SortField::CreatedAt => (
                        String::new(),
                        p.sort_key(SortField::CreatedAt).parse().unwrap_or(0),
                        p.id.clone(),
                    ),
                }
            };
            let mut found: Vec<Project> = rows
                .iter()
                .filter(|(t, p)| {
                    t == tenant.as_str()
                        && p.archived == query.archived
                        && needle
                            .as_ref()
                            .is_none_or(|n| p.name.to_lowercase().contains(n))
                        && query.name.as_ref().is_none_or(|n| &p.name == n)
                        && query.labels.iter().all(|l| p.labels.contains(l))
                })
                .map(|(_, p)| p.clone())
                .collect();
            found.sort_by_key(|p| key(p));
            if query.descending {
                found.reverse();
            }
            if let Some((after_key, after_id)) = &query.after {
                let last = match query.sort {
                    SortField::Name => (after_key.clone(), 0, after_id.clone()),
                    SortField::CreatedAt => (
                        String::new(),
                        after_key.parse().unwrap_or(0),
                        after_id.clone(),
                    ),
                };
                found.retain(|p| {
                    if query.descending {
                        key(p) < last
                    } else {
                        key(p) > last
                    }
                });
            }
            found.truncate(query.limit as usize + 1);
            Ok(found)
        })
    }

    fn labels<'a>(
        &'a self,
        tenant: &'a TenantId,
        prefix: Option<&'a str>,
        limit: u32,
        after: Option<&'a str>,
    ) -> Fut<'a, Result<Vec<LabelUsage>, ProjectError>> {
        Box::pin(async move {
            let rows = self
                .rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let mut counts: std::collections::BTreeMap<(String, String), u64> = Default::default();
            for (_, p) in rows
                .iter()
                .filter(|(t, p)| t == tenant.as_str() && !p.archived)
            {
                for label in &p.labels {
                    *counts
                        .entry((label.to_lowercase(), label.clone()))
                        .or_default() += 1;
                }
            }
            let prefix = prefix.map(str::to_lowercase);
            Ok(counts
                .into_iter()
                .filter(|((lower, label), _)| {
                    prefix.as_ref().is_none_or(|p| lower.starts_with(p))
                        && after.is_none_or(|a| {
                            (lower.as_str(), label.as_str()) > (a.to_lowercase().as_str(), a)
                        })
                })
                .take(limit as usize + 1)
                .map(|((_, label), count)| LabelUsage { label, count })
                .collect())
        })
    }

    fn delete<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
    ) -> Fut<'a, Result<(), ProjectError>> {
        Box::pin(async move {
            let mut rows = self
                .rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let position = rows
                .iter()
                .position(|(t, p)| t == tenant.as_str() && p.id == id)
                .ok_or(ProjectError::NotFound)?;
            if rows[position].1.etag() != expected_etag {
                return Err(ProjectError::PreconditionFailed);
            }
            rows.remove(position);
            // What the database function removes with the project (ADR 0022).
            let services: Vec<String> = lock(&self.services)
                .iter()
                .filter(|(_, s)| s.project_id == id)
                .map(|(_, s)| s.id.clone())
                .collect();
            let versions: Vec<String> = lock(&self.versions)
                .iter()
                .filter(|(_, v)| services.contains(&v.service_id))
                .map(|(_, v)| v.id.clone())
                .collect();
            let trains: Vec<String> = lock(&self.trains)
                .iter()
                .filter(|(_, t)| t.project_id == id)
                .map(|(_, t)| t.id.clone())
                .collect();
            lock(&self.stages).remove(id);
            lock(&self.events).retain(|(_, e)| !versions.contains(&e.service_version_id));
            lock(&self.versions).retain(|(_, v)| !versions.contains(&v.id));
            lock(&self.services).retain(|(_, s)| !services.contains(&s.id));
            lock(&self.members).retain(|(_, train, _, _)| !trains.contains(train));
            lock(&self.milestones).retain(|(_, m)| !trains.contains(&m.train_id));
            lock(&self.trains).retain(|(_, t)| !trains.contains(&t.id));
            let webhooks: Vec<String> = lock(&self.webhooks)
                .iter()
                .filter(|(_, w, _)| w.project_id == id)
                .map(|(_, w, _)| w.id.clone())
                .collect();
            lock(&self.webhooks).retain(|(_, w, _)| !webhooks.contains(&w.id));
            lock(&self.deliveries).retain(|(_, w, _)| !webhooks.contains(w));
            Ok(())
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: ProjectChange,
    ) -> Fut<'a, Result<Project, ProjectError>> {
        Box::pin(async move {
            let mut rows = self
                .rows
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let position = rows
                .iter()
                .position(|(t, p)| t == tenant.as_str() && p.id == id)
                .ok_or(ProjectError::NotFound)?;
            if rows[position].1.etag() != expected_etag {
                return Err(ProjectError::PreconditionFailed);
            }
            if let Some(name) = &change.patch.name {
                let taken = rows
                    .iter()
                    .any(|(t, p)| t == tenant.as_str() && p.id != id && &p.name == name);
                if taken {
                    return Err(ProjectError::Conflict);
                }
            }
            let project = &mut rows[position].1;
            if let Some(name) = change.patch.name {
                project.name = name;
            }
            if let Some(description) = change.patch.description {
                project.description = Some(description);
            }
            if let Some(labels) = change.patch.labels {
                project.labels = labels;
            }
            if let Some(archived) = change.patch.archived {
                project.archived = archived;
            }
            project.updated_at = Some(change.at);
            Ok(project.clone())
        })
    }
}

impl InMemoryProjects {
    fn has_project(&self, tenant: &TenantId, project_id: &str) -> bool {
        let rows = self
            .rows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        rows.iter()
            .any(|(t, p)| t == tenant.as_str() && p.id == project_id)
    }
}

impl ArchivedProjects for InMemoryProjects {
    fn in_archived_project<'a>(
        &'a self,
        tenant: &'a TenantId,
        owner: Owner<'a>,
    ) -> Fut<'a, Result<bool, Unreachable>> {
        Box::pin(async move { Ok(self.is_in_archived_project(tenant.as_str(), owner)) })
    }
}

impl InMemoryProjects {
    fn is_in_archived_project(&self, tenant: &str, owner: Owner<'_>) -> bool {
        let of_version = |id: &str| {
            lock(&self.versions)
                .iter()
                .find(|(t, v)| t == tenant && v.id == id)
                .map(|(_, v)| v.project_id.clone())
        };
        let project = match owner {
            Owner::Project(id) => Some(id.to_owned()),
            Owner::Service(id) => lock(&self.services)
                .iter()
                .find(|(t, s)| t == tenant && s.id == id)
                .map(|(_, s)| s.project_id.clone()),
            Owner::Version(id) => of_version(id),
            Owner::Train(id) => lock(&self.trains)
                .iter()
                .find(|(t, x)| t == tenant && x.id == id)
                .map(|(_, x)| x.project_id.clone()),
            Owner::Webhook(id) => lock(&self.webhooks)
                .iter()
                .find(|(t, w, _)| t == tenant && w.id == id)
                .map(|(_, w, _)| w.project_id.clone()),
        };
        project.is_some_and(|id| {
            lock(&self.rows)
                .iter()
                .any(|(t, p)| t == tenant && p.id == id && p.archived)
        })
    }
}

impl StageRepository for InMemoryProjects {
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        include_archived: bool,
    ) -> Fut<'a, Result<Vec<StageItem>, StageError>> {
        Box::pin(async move {
            if !self.has_project(tenant, project_id) {
                return Err(StageError::NotFound);
            }
            let all = self
                .stages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            Ok(in_order(
                all.get(project_id).map_or(&[][..], Vec::as_slice),
                include_archived,
            ))
        })
    }

    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        name: &'a str,
        actor: crate::projects::Actor,
        at: SystemTime,
    ) -> Fut<'a, Result<StageItem, StageError>> {
        Box::pin(async move {
            if !self.has_project(tenant, project_id) {
                return Err(StageError::NotFound);
            }
            let mut all = self
                .stages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let items = all.entry(project_id.to_owned()).or_default();
            let position = check_create(items, name)?;
            let stage = StageItem {
                id: format!(
                    "20000000-0000-4000-8000-{:012x}",
                    items.len() + 1000 + project_id.len()
                ),
                project_id: project_id.to_owned(),
                name: name.to_owned(),
                position,
                release_of_record: false,
                archived: false,
                created_at: at,
                created_by: actor,
                updated_at: None,
            };
            items.push(stage.clone());
            Ok(stage)
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        stage_id: &'a str,
        change: StageChange,
        at: SystemTime,
    ) -> Fut<'a, Result<StageItem, StageError>> {
        Box::pin(async move {
            if !self.has_project(tenant, project_id) {
                return Err(StageError::NotFound);
            }
            let mut all = self
                .stages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let items = all.get_mut(project_id).ok_or(StageError::NotFound)?;
            let mut next = check_update(items, stage_id, &change)?;
            next.updated_at = Some(at);
            if next.release_of_record {
                for s in items.iter_mut() {
                    s.release_of_record = false;
                }
            }
            let slot = items
                .iter_mut()
                .find(|s| s.id == stage_id)
                .ok_or(StageError::NotFound)?;
            *slot = next.clone();
            Ok(next)
        })
    }

    fn reorder<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        ids: Vec<String>,
        at: SystemTime,
    ) -> Fut<'a, Result<Vec<StageItem>, StageError>> {
        Box::pin(async move {
            if !self.has_project(tenant, project_id) {
                return Err(StageError::NotFound);
            }
            let mut all = self
                .stages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let items = all.get_mut(project_id).ok_or(StageError::NotFound)?;
            check_reorder(items, &ids)?;
            for (position, id) in ids.iter().enumerate() {
                if let Some(s) = items.iter_mut().find(|s| &s.id == id) {
                    s.position = i32::try_from(position).unwrap_or(i32::MAX);
                    s.updated_at = Some(at);
                }
            }
            Ok(in_order(items, false))
        })
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl ServiceRepository for InMemoryProjects {
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ServiceRecord,
    ) -> Fut<'a, Result<ServiceItem, ServiceError>> {
        Box::pin(async move {
            let known = lock(&self.rows)
                .iter()
                .any(|(t, p)| t == tenant.as_str() && p.id == record.project_id);
            if !known {
                return Err(ServiceError::NotFound);
            }
            let mut rows = lock(&self.services);
            if rows
                .iter()
                .any(|(_, s)| s.project_id == record.project_id && s.name == record.name)
            {
                return Err(ServiceError::Conflict);
            }
            let item = ServiceItem {
                id: format!("20000000-0000-4000-8000-{:012x}", rows.len() + 1),
                project_id: record.project_id,
                name: record.name,
                description: record.description,
                purl: record.purl,
                tags: record.tags,
                version_rule: record.version_rule,
                archived: false,
                created_at: record.at,
                created_by: record.actor,
                updated_at: None,
                latest_version: None,
            };
            rows.push((tenant.to_string(), item.clone()));
            Ok(item)
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<ServiceItem>, ServiceError>> {
        Box::pin(async move {
            Ok(lock(&self.services)
                .iter()
                .find(|(t, s)| t == tenant.as_str() && s.id == id)
                .map(|(_, s)| self.with_latest(s.clone())))
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a ServiceQuery,
    ) -> Fut<'a, Result<Vec<ServiceItem>, ServiceError>> {
        Box::pin(async move {
            let known = lock(&self.rows)
                .iter()
                .any(|(t, p)| t == tenant.as_str() && p.id == project_id);
            if !known {
                return Err(ServiceError::NotFound);
            }
            let needle = query.q.as_deref().map(str::to_lowercase);
            let filters = query.filters();
            let key = |s: &ServiceItem| -> (String, i64, String) {
                match query.sort {
                    SortField::Name => (s.name.clone(), 0, s.id.clone()),
                    SortField::CreatedAt => (
                        String::new(),
                        s.sort_key(SortField::CreatedAt).parse().unwrap_or(0),
                        s.id.clone(),
                    ),
                }
            };
            let mut found: Vec<ServiceItem> = lock(&self.services)
                .iter()
                .filter(|(t, s)| {
                    t == tenant.as_str()
                        && s.project_id == project_id
                        && !s.archived
                        && needle
                            .as_ref()
                            .is_none_or(|n| s.name.to_lowercase().contains(n))
                        && query.name.as_ref().is_none_or(|n| &s.name == n)
                        && filters.iter().all(|f| f.matches(&s.tags))
                })
                .map(|(_, s)| s.clone())
                .collect();
            found.sort_by_key(|s| key(s));
            if query.descending {
                found.reverse();
            }
            if let Some((after_key, after_id)) = &query.after {
                let last = match query.sort {
                    SortField::Name => (after_key.clone(), 0, after_id.clone()),
                    SortField::CreatedAt => (
                        String::new(),
                        after_key.parse().unwrap_or(0),
                        after_id.clone(),
                    ),
                };
                found.retain(|s| {
                    if query.descending {
                        key(s) < last
                    } else {
                        key(s) > last
                    }
                });
            }
            found.truncate(query.limit as usize + 1);
            Ok(found.into_iter().map(|s| self.with_latest(s)).collect())
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: ServiceChange,
    ) -> Fut<'a, Result<ServiceItem, ServiceError>> {
        Box::pin(async move {
            let mut rows = lock(&self.services);
            let item = rows
                .iter_mut()
                .find(|(t, s)| t == tenant.as_str() && s.id == id)
                .map(|(_, s)| s)
                .ok_or(ServiceError::NotFound)?;
            if item.etag() != expected_etag {
                return Err(ServiceError::PreconditionFailed);
            }
            if let Some(description) = change.patch.description {
                item.description = Some(description);
            }
            if let Some(purl) = change.patch.purl {
                item.purl = Some(purl);
            }
            if let Some(tags) = change.patch.tags {
                item.tags = tags;
            }
            if let Some(archived) = change.patch.archived {
                item.archived = archived;
            }
            if let Some(rule) = change.version_rule {
                item.version_rule = rule;
            }
            item.updated_at = Some(change.at);
            Ok(item.clone())
        })
    }
}

impl StageRuleRepository for InMemoryProjects {
    fn load<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
    ) -> Fut<'a, Result<Option<RulesState>, StageRuleError>> {
        Box::pin(async move {
            let Some(project) = lock(&self.services)
                .iter()
                .find(|(t, s)| t == tenant.as_str() && s.id == service_id)
                .map(|(_, s)| s.project_id.clone())
            else {
                return Ok(None);
            };
            let stages = lock(&self.stages)
                .get(&project)
                .map(|items| {
                    crate::stages::in_order(items, false)
                        .into_iter()
                        .map(|s| s.id)
                        .collect()
                })
                .unwrap_or_default();
            let (rev, stored) = lock(&self.rules)
                .get(service_id)
                .cloned()
                .unwrap_or_default();
            Ok(Some(RulesState {
                stages,
                stored,
                rev,
            }))
        })
    }

    fn replace<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        expected_rev: i64,
        items: Vec<RuleInput>,
    ) -> Fut<'a, Result<RulesState, StageRuleError>> {
        Box::pin(async move {
            {
                let mut rules = lock(&self.rules);
                let known = lock(&self.services)
                    .iter()
                    .any(|(t, s)| t == tenant.as_str() && s.id == service_id);
                if !known {
                    return Err(StageRuleError::NotFound);
                }
                let entry = rules.entry(service_id.to_owned()).or_default();
                if entry.0 != expected_rev {
                    return Err(StageRuleError::PreconditionFailed);
                }
                *entry = (expected_rev + 1, items);
            }
            self.load(tenant, service_id)
                .await?
                .ok_or(StageRuleError::NotFound)
        })
    }
}

impl VersionRepository for InMemoryProjects {
    fn find<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        version: &'a str,
    ) -> Fut<'a, Result<Lookup, VersionError>> {
        Box::pin(async move {
            let known = lock(&self.services)
                .iter()
                .any(|(t, s)| t == tenant.as_str() && s.id == service_id);
            if !known {
                return Ok(Lookup::NoService);
            }
            Ok(lock(&self.versions)
                .iter()
                .find(|(t, v)| {
                    t == tenant.as_str() && v.service_id == service_id && v.version == version
                })
                .map_or(Lookup::Missing, |(_, v)| Lookup::Found(Box::new(v.clone()))))
        })
    }

    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: VersionRecord,
    ) -> Fut<'a, Result<VersionItem, VersionError>> {
        Box::pin(async move {
            let (project_id, service_name, rule) = lock(&self.services)
                .iter()
                .find(|(t, s)| t == tenant.as_str() && s.id == record.service_id)
                .map(|(_, s)| (s.project_id.clone(), s.name.clone(), s.version_rule.clone()))
                .ok_or(VersionError::NotFound)?;
            let mut rows = lock(&self.versions);
            if rows
                .iter()
                .any(|(_, v)| v.service_id == record.service_id && v.version == record.version)
            {
                return Err(VersionError::Conflict);
            }
            if let Some(problem) = rule_problem(rule.as_ref(), "#/path/version", &record.version) {
                return Err(VersionError::Invalid(vec![problem]));
            }
            let item = VersionItem {
                id: format!("30000000-0000-4000-8000-{:012x}", rows.len() + 1),
                service_id: record.service_id,
                project_id,
                service_name,
                version: record.version,
                release_notes: record.release_notes,
                tags: record.tags,
                archived: false,
                created_at: record.at,
                created_by: record.actor,
                updated_at: None,
            };
            rows.push((tenant.to_string(), item.clone()));
            Ok(item)
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<VersionItem>, VersionError>> {
        Box::pin(async move {
            self.single_reads.fetch_add(1, Ordering::SeqCst);
            Ok(lock(&self.versions)
                .iter()
                .find(|(t, v)| t == tenant.as_str() && v.id == id)
                .map(|(_, v)| v.clone()))
        })
    }

    fn get_many<'a>(
        &'a self,
        tenant: &'a TenantId,
        ids: &'a [String],
    ) -> Fut<'a, Result<Vec<VersionItem>, VersionError>> {
        Box::pin(async move {
            Ok(lock(&self.versions)
                .iter()
                .filter(|(t, v)| t == tenant.as_str() && ids.contains(&v.id))
                .map(|(_, v)| v.clone())
                .collect())
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        query: &'a VersionQuery,
    ) -> Fut<'a, Result<Vec<VersionItem>, VersionError>> {
        Box::pin(async move {
            let known = lock(&self.services)
                .iter()
                .any(|(t, s)| t == tenant.as_str() && s.id == service_id);
            if !known {
                return Err(VersionError::NotFound);
            }
            let filters = query.filters();
            // Parseable versions first in both directions, then the key.
            let rank = |v: &VersionItem| -> (bool, String, String) {
                let unparseable = !tracersaurus_domain::sort_key(&v.version).parseable;
                (
                    unparseable && query.sort == VersionSort::Version,
                    v.sort_key(query.sort),
                    v.id.clone(),
                )
            };
            let numeric = |key: &str| -> String {
                // Microsecond keys compare as numbers: pad them.
                if query.sort == VersionSort::CreatedAt {
                    format!("{:020}", key.parse::<i64>().unwrap_or(0))
                } else {
                    key.to_owned()
                }
            };
            let mut found: Vec<VersionItem> = lock(&self.versions)
                .iter()
                .filter(|(t, v)| {
                    t == tenant.as_str()
                        && v.service_id == service_id
                        && (query.include_archived || !v.archived)
                        && filters.iter().all(|f| f.matches(&v.tags))
                })
                .map(|(_, v)| v.clone())
                .collect();
            found.sort_by(|a, b| {
                let (ra, rb) = (rank(a), rank(b));
                let keys = (numeric(&ra.1), &ra.2).cmp(&(numeric(&rb.1), &rb.2));
                ra.0.cmp(&rb.0).then(if query.descending {
                    keys.reverse()
                } else {
                    keys
                })
            });
            if let Some((after_key, after_id)) = &query.after {
                let last_unparseable =
                    query.sort == VersionSort::Version && after_key.starts_with('B');
                let last = (numeric(after_key), after_id.clone());
                found.retain(|v| {
                    let r = rank(v);
                    let here = (numeric(&r.1), r.2.clone());
                    if r.0 != last_unparseable {
                        return r.0 && !last_unparseable;
                    }
                    if query.descending {
                        here < last
                    } else {
                        here > last
                    }
                });
            }
            found.truncate(query.limit as usize + 1);
            Ok(found)
        })
    }

    fn overwrite<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        change: VersionChange,
    ) -> Fut<'a, Result<(VersionItem, bool), VersionError>> {
        Box::pin(async move {
            let mut rows = lock(&self.versions);
            let (_, item) = rows
                .iter_mut()
                .find(|(t, v)| t == tenant.as_str() && v.id == id)
                .ok_or(VersionError::NotFound)?;
            if item.archived {
                return Err(VersionError::Archived);
            }
            if !change.patch.changes(item) {
                return Ok((item.clone(), false));
            }
            let at = change_time(change.at, item);
            if let Some(notes) = change.patch.release_notes {
                item.release_notes = Some(notes);
            }
            if let Some(tags) = change.patch.tags {
                item.tags = tags;
            }
            item.updated_at = Some(at);
            Ok((item.clone(), true))
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: VersionChange,
    ) -> Fut<'a, Result<VersionItem, VersionError>> {
        Box::pin(async move {
            let mut rows = lock(&self.versions);
            let item = rows
                .iter_mut()
                .find(|(t, v)| t == tenant.as_str() && v.id == id)
                .map(|(_, v)| v)
                .ok_or(VersionError::NotFound)?;
            if item.etag() != expected_etag {
                return Err(VersionError::PreconditionFailed);
            }
            if let Some(notes) = change.patch.release_notes {
                item.release_notes = Some(notes);
            }
            if let Some(tags) = change.patch.tags {
                item.tags = tags;
            }
            if let Some(archived) = change.patch.archived {
                item.archived = archived;
            }
            item.updated_at = Some(change.at);
            Ok(item.clone())
        })
    }
}

impl InMemoryProjects {
    /// The requirement of a stage for a service: optional without a stored rule.
    fn requirement_of(&self, service_id: &str, stage_id: &str) -> Requirement {
        lock(&self.rules)
            .get(service_id)
            .and_then(|(_, items)| items.iter().find(|r| r.stage_id == stage_id))
            .map_or(Requirement::Optional, |r| r.requirement)
    }

    /// Service and stage of every version of the project published at `time`.
    fn published(&self, tenant: &str, project_id: &str, time: SystemTime) -> Vec<(String, String)> {
        let versions: Vec<VersionItem> = lock(&self.versions)
            .iter()
            .filter(|(t, v)| t == tenant && v.project_id == project_id)
            .map(|(_, v)| v.clone())
            .collect();
        let stages: Vec<String> = lock(&self.stages)
            .get(project_id)
            .into_iter()
            .flatten()
            .map(|s| s.id.clone())
            .collect();
        let mut found = Vec::new();
        for version in versions {
            let events = self.events_of(tenant, &version.id);
            for stage in &stages {
                let facts: Vec<_> = events
                    .iter()
                    .filter(|e| e.stage_id == *stage)
                    .map(StageEventItem::facts)
                    .collect();
                if published_at(&facts, time).is_some() {
                    found.push((version.service_id.clone(), stage.clone()));
                }
            }
        }
        found
    }

    /// The events of a version, oldest first, with `superseded_by` filled in.
    fn events_of(&self, tenant: &str, version_id: &str) -> Vec<StageEventItem> {
        ordered(
            lock(&self.events)
                .iter()
                .filter(|(t, e)| t == tenant && e.service_version_id == version_id)
                .map(|(_, e)| e.clone())
                .collect(),
        )
    }
}

/// Oldest first, and `superseded_by` derived from the `supersedes` of the others.
fn ordered(mut events: Vec<StageEventItem>) -> Vec<StageEventItem> {
    let pairs: Vec<(String, String)> = events
        .iter()
        .filter_map(|e| e.supersedes.clone().map(|s| (s, e.id.clone())))
        .collect();
    for event in &mut events {
        event.superseded_by = pairs
            .iter()
            .find(|(old, _)| *old == event.id)
            .map(|(_, new)| new.clone());
    }
    events.sort_by(|a, b| (a.recorded_at, &a.id).cmp(&(b.recorded_at, &b.id)));
    events
}

impl ReleaseRepository for InMemoryProjects {
    fn place<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
        service: &'a str,
    ) -> Fut<'a, Result<Option<Place>, ReleaseError>> {
        Box::pin(async move {
            let rows = lock(&self.rows);
            let own = || {
                rows.iter()
                    .filter(|(t, _)| t == tenant.as_str())
                    .map(|(_, p)| p)
            };
            let Some(found) = own()
                .find(|p| p.id == project)
                .or_else(|| own().find(|p| p.name == project))
            else {
                return Ok(None);
            };
            Ok(Some(Place {
                project_id: found.id.clone(),
                archived: found.archived,
                stages: self
                    .stages_of(&found.id)
                    .into_iter()
                    .map(|s| (s.id, s.name))
                    .collect(),
                has_service: lock(&self.services)
                    .iter()
                    .any(|(_, s)| s.project_id == found.id && s.name == service),
            }))
        })
    }

    fn store<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ReleaseRecord,
    ) -> Fut<'a, Result<Stored, ReleaseError>> {
        Box::pin(async move {
            let known = lock(&self.services)
                .iter()
                .find(|(_, s)| {
                    s.project_id == record.service.project_id && s.name == record.service.name
                })
                .map(|(_, s)| s.clone());
            if known.as_ref().is_some_and(|s| s.archived) {
                return Err(archived("service"));
            }
            let service_created = known.is_none();
            let service = match known {
                Some(service) => service,
                None => ServiceRepository::create(self, tenant, record.service.clone())
                    .await
                    .map_err(|_| ReleaseError::Unavailable)?,
            };
            let known = lock(&self.versions)
                .iter()
                .find(|(_, v)| v.service_id == service.id && v.version == record.version.version)
                .map(|(_, v)| v.clone());
            if known.as_ref().is_some_and(|v| v.archived) {
                return Err(ReleaseError::VersionArchived);
            }
            let version_created = known.is_none();
            let mut version = match known {
                Some(version) => version,
                None => {
                    if let Some(problem) = rule_problem(
                        service.version_rule.as_ref(),
                        "/version",
                        &record.version.version,
                    ) {
                        return Err(ReleaseError::Invalid {
                            problems: vec![problem],
                            allowed: vec![],
                        });
                    }
                    let mut new = record.version.clone();
                    new.service_id = service.id.clone();
                    VersionRepository::create(self, tenant, new)
                        .await
                        .map_err(|_| ReleaseError::Unavailable)?
                }
            };
            let mut row = None;
            if let Some(stage) = &record.stage {
                let all = self.events_of(tenant.as_str(), &version.id);
                let last = all.iter().map(|e| e.recorded_at).max();
                let at_stage: Vec<_> = all
                    .into_iter()
                    .filter(|e| e.stage_id == stage.stage_id)
                    .collect();
                row = stage
                    .decide(&service.project_id, &at_stage, last)?
                    .map(|row| (stage.stage_id.clone(), row));
            }
            let change = record.change_to(&version);
            let version_changed = change.is_some();
            if let Some(change) = change {
                let etag = version.etag();
                version = VersionRepository::update(self, tenant, &version.id, &etag, change)
                    .await
                    .map_err(|_| ReleaseError::Unavailable)?;
            }
            let mut event_id = None;
            if let Some((stage_id, row)) = row {
                let key = event_key(&row);
                let decide: Decider = Box::new(move |_| Ok(Decision::Insert(Box::new(row))));
                let recorded = self
                    .record(tenant, &version.id, &stage_id, &key, decide)
                    .await
                    .map_err(|_| ReleaseError::Unavailable)?;
                event_id = Some(recorded.event.id);
            }
            Ok(Stored {
                version,
                service_created,
                version_created,
                version_changed,
                event_id,
            })
        })
    }
}

impl StageEventRepository for InMemoryProjects {
    fn record<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        stage_id: &'a str,
        key: &'a str,
        decide: Decider,
    ) -> Fut<'a, Result<Recorded, StageEventError>> {
        Box::pin(async move {
            // One lock for the whole step stands in for the row lock of the database.
            let mut store = lock(&self.events);
            let version = lock(&self.versions)
                .iter()
                .find(|(t, v)| t == tenant.as_str() && v.id == service_version_id)
                .map(|(_, v)| v.clone())
                .ok_or(StageEventError::NotFound)?;
            let stages = lock(&self.stages)
                .get(&version.project_id)
                .cloned()
                .unwrap_or_default();
            let stage_active = stages.iter().any(|s| s.id == stage_id && !s.archived);
            let requirement = self.requirement_of(&version.service_id, stage_id);
            let skippable = crate::stages::in_order(&stages, false)
                .into_iter()
                .filter(|s| {
                    self.requirement_of(&version.service_id, &s.id) == Requirement::Optional
                })
                .map(|s| s.name)
                .collect();
            let all = ordered(
                store
                    .iter()
                    .filter(|(t, e)| {
                        t == tenant.as_str() && e.service_version_id == service_version_id
                    })
                    .map(|(_, e)| e.clone())
                    .collect(),
            );
            let map_key = (
                tenant.to_string(),
                service_version_id.to_owned(),
                key.to_owned(),
            );
            let replay = lock(&self.keys).get(&map_key).and_then(|(request, id)| {
                all.iter()
                    .find(|e| &e.id == id)
                    .map(|e| (request.clone(), e.clone()))
            });
            let last_recorded_at = all.iter().map(|e| e.recorded_at).max();
            let snapshot = Snapshot {
                last_recorded_at,
                version_archived: version.archived,
                project_id: version.project_id.clone(),
                stage_active,
                requirement,
                skippable,
                events: all
                    .iter()
                    .filter(|e| e.stage_id == stage_id)
                    .cloned()
                    .collect(),
                replay: replay.clone(),
            };
            match decide(&snapshot)? {
                Decision::Replay => {
                    let (_, event) = replay.ok_or(StageEventError::Unavailable)?;
                    Ok(Recorded {
                        event,
                        replayed: true,
                    })
                }
                Decision::Insert(row) => {
                    let event = StageEventItem {
                        id: format!("40000000-0000-4000-8000-{:012x}", store.len() + 1),
                        service_version_id: service_version_id.to_owned(),
                        project_id: row.project_id,
                        stage_id: stage_id.to_owned(),
                        kind: row.kind,
                        planned_date: row.planned_date,
                        actual_at: row.actual_at,
                        reason: row.reason,
                        requirement_at_event: row.requirement_at_event,
                        supersedes: row.supersedes,
                        superseded_by: None,
                        source: row.source,
                        recorded_at: row.recorded_at,
                        recorded_by: row.recorded_by,
                    };
                    lock(&self.keys).insert(map_key, (row.request, event.id.clone()));
                    let superseded = event.supersedes.as_ref().and_then(|old| {
                        store
                            .iter()
                            .find(|(_, e)| &e.id == old)
                            .map(|(_, e)| e.kind)
                    });
                    self.deliver(tenant.as_str(), &event, superseded);
                    store.push((tenant.to_string(), event.clone()));
                    Ok(Recorded {
                        event,
                        replayed: false,
                    })
                }
            }
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
        stage_id: Option<&'a str>,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<StageEventItem>, StageEventError>> {
        Box::pin(async move {
            let known = lock(&self.versions)
                .iter()
                .any(|(t, v)| t == tenant.as_str() && v.id == service_version_id);
            if !known {
                return Err(StageEventError::NotFound);
            }
            Ok(self
                .events_of(tenant.as_str(), service_version_id)
                .into_iter()
                .filter(|e| stage_id.is_none_or(|s| e.stage_id == s))
                .filter(|e| {
                    after.as_ref().is_none_or(|(k, id)| {
                        (e.sort_key(), e.id.clone()) > (k.clone(), id.clone())
                    })
                })
                .take(limit as usize + 1)
                .collect())
        })
    }

    fn overview<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<Option<Overview>, StageEventError>> {
        Box::pin(async move {
            self.single_reads.fetch_add(1, Ordering::SeqCst);
            self.overview_of(tenant, service_version_id)
        })
    }

    fn overviews<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<HashMap<String, Overview>, StageEventError>> {
        Box::pin(async move {
            let mut found = HashMap::new();
            for id in service_version_ids {
                if let Some(overview) = self.overview_of(tenant, id)? {
                    found.insert(id.clone(), overview);
                }
            }
            Ok(found)
        })
    }
}

impl ReleaseOverviewRepository for InMemoryProjects {
    fn scan<'a>(
        &'a self,
        tenant: &'a TenantId,
        scan: &'a ScheduleScan,
    ) -> Fut<'a, Result<Vec<SchedulePair>, ReleaseOverviewError>> {
        Box::pin(async move {
            ScheduleRepository::scan(self, tenant, scan)
                .await
                .map_err(|_| ReleaseOverviewError::Unavailable)
        })
    }

    fn overviews<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<HashMap<String, Overview>, ReleaseOverviewError>> {
        Box::pin(async move {
            StageEventRepository::overviews(self, tenant, service_version_ids)
                .await
                .map_err(|_| ReleaseOverviewError::Unavailable)
        })
    }

    fn heads<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<Vec<ReleaseHead>, ReleaseOverviewError>> {
        Box::pin(async move {
            Ok(service_version_ids
                .iter()
                .filter_map(|id| self.release_head(tenant.as_str(), id))
                .collect())
        })
    }

    fn links<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_ids: &'a [String],
    ) -> Fut<'a, Result<LinkSet, ReleaseOverviewError>> {
        Box::pin(async move {
            let side = |upstream| {
                service_version_ids
                    .iter()
                    .flat_map(|id| self.linked(tenant.as_str(), id, upstream))
                    .collect()
            };
            Ok(LinkSet {
                upstream: side(true),
                downstream: side(false),
            })
        })
    }
}

fn train_item(tenant: &str, store: &InMemoryProjects, id: &str) -> Option<TrainItem> {
    lock(&store.trains)
        .iter()
        .find(|(t, x)| t == tenant && x.id == id)
        .map(|(_, x)| x.clone())
}

impl TrainRepository for InMemoryProjects {
    fn find<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        name: &'a str,
    ) -> Fut<'a, Result<TrainLookup, TrainError>> {
        Box::pin(async move {
            let known = lock(&self.rows)
                .iter()
                .any(|(t, p)| t == tenant.as_str() && p.id == project_id);
            if !known {
                return Ok(TrainLookup::NoProject);
            }
            Ok(lock(&self.trains)
                .iter()
                .find(|(t, x)| t == tenant.as_str() && x.project_id == project_id && x.name == name)
                .map_or(TrainLookup::Missing, |(_, x)| {
                    TrainLookup::Found(Box::new(x.clone()))
                }))
        })
    }

    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: TrainRecord,
    ) -> Fut<'a, Result<TrainItem, TrainError>> {
        Box::pin(async move {
            let known = lock(&self.rows)
                .iter()
                .any(|(t, p)| t == tenant.as_str() && p.id == record.project_id);
            if !known {
                return Err(TrainError::NotFound);
            }
            let mut rows = lock(&self.trains);
            if rows
                .iter()
                .any(|(_, x)| x.project_id == record.project_id && x.name == record.name)
            {
                return Err(TrainError::Conflict("the name is taken".to_owned()));
            }
            let item = TrainItem {
                id: format!("50000000-0000-4000-8000-{:012x}", rows.len() + 1),
                project_id: record.project_id,
                name: record.name,
                description: record.input.description,
                start_date: record.input.start_date,
                end_date: record.input.end_date,
                archived: false,
                created_at: record.at,
                created_by: record.actor,
                updated_at: None,
            };
            rows.push((tenant.to_string(), item.clone()));
            Ok(item)
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<TrainItem>, TrainError>> {
        Box::pin(async move { Ok(train_item(tenant.as_str(), self, id)) })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: TrainChange,
    ) -> Fut<'a, Result<TrainItem, TrainError>> {
        Box::pin(async move {
            let mut rows = lock(&self.trains);
            let (_, item) = rows
                .iter_mut()
                .find(|(t, x)| t == tenant.as_str() && x.id == id)
                .ok_or(TrainError::NotFound)?;
            if item.etag() != expected_etag {
                return Err(TrainError::PreconditionFailed);
            }
            let patch = change.patch;
            if let Some(d) = patch.description {
                item.description = Some(d);
            }
            if let Some(d) = patch.start_date {
                item.start_date = d;
            }
            if let Some(d) = patch.end_date {
                item.end_date = d;
            }
            if let Some(a) = patch.archived {
                item.archived = a;
            }
            item.updated_at = Some(change.at);
            Ok(item.clone())
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a TrainQuery,
    ) -> Fut<'a, Result<Vec<TrainItem>, TrainError>> {
        Box::pin(async move {
            let known = lock(&self.rows)
                .iter()
                .any(|(t, p)| t == tenant.as_str() && p.id == project_id);
            if !known {
                return Err(TrainError::NotFound);
            }
            let needle = query.q.as_ref().map(|q| q.to_lowercase());
            let mut found: Vec<TrainItem> = lock(&self.trains)
                .iter()
                .filter(|(t, x)| {
                    t == tenant.as_str()
                        && x.project_id == project_id
                        && (query.include_archived || !x.archived)
                        && needle
                            .as_ref()
                            .is_none_or(|n| x.name.to_lowercase().contains(n))
                        && match (&query.from, &query.to) {
                            (Some(from), Some(to)) => x.start_date <= *to && x.end_date >= *from,
                            _ => true,
                        }
                })
                .map(|(_, x)| x.clone())
                .collect();
            let sort: TrainSort = query.sort;
            found.sort_by(|a, b| {
                let keys = (a.sort_key(sort), &a.id).cmp(&(b.sort_key(sort), &b.id));
                if query.descending {
                    keys.reverse()
                } else {
                    keys
                }
            });
            let found = found.into_iter().filter(|x| {
                query.after.as_ref().is_none_or(|(key, id)| {
                    let keys = (x.sort_key(sort), x.id.clone()).cmp(&(key.clone(), id.clone()));
                    if query.descending {
                        keys.is_lt()
                    } else {
                        keys.is_gt()
                    }
                })
            });
            Ok(found.take(query.limit as usize + 1).collect())
        })
    }

    fn add_member<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        service_version_id: &'a str,
        _actor: crate::projects::Actor,
        _at: SystemTime,
    ) -> Fut<'a, Result<MemberOutcome, TrainError>> {
        Box::pin(async move {
            let train = train_item(tenant.as_str(), self, train_id).ok_or(TrainError::NotFound)?;
            let version = lock(&self.versions)
                .iter()
                .find(|(t, v)| t == tenant.as_str() && v.id == service_version_id)
                .map(|(_, v)| v.clone())
                .ok_or(TrainError::NotFound)?;
            let mut members = lock(&self.members);
            if members
                .iter()
                .any(|(_, t, v, _)| t == train_id && v == service_version_id)
            {
                return Ok(MemberOutcome::Already);
            }
            if train.archived {
                return Err(TrainError::Archived);
            }
            if version.project_id != train.project_id {
                return Err(TrainError::Invalid(vec![
                    tracersaurus_domain::FieldProblem {
                        pointer: "#/path/serviceVersionId".to_owned(),
                        message: "the version belongs to another project".to_owned(),
                    },
                ]));
            }
            let taken = members
                .iter()
                .find(|(_, t, _, s)| t == train_id && *s == version.service_id)
                .and_then(|(_, _, v, _)| {
                    lock(&self.versions)
                        .iter()
                        .find(|(_, x)| x.id == *v)
                        .map(|(_, x)| x.version.clone())
                });
            if let Some(other) = taken {
                return Err(TrainError::Conflict(format!(
                    "the train holds {} {other} already",
                    version.service_name
                )));
            }
            members.push((
                tenant.to_string(),
                train_id.to_owned(),
                service_version_id.to_owned(),
                version.service_id,
            ));
            Ok(MemberOutcome::Added)
        })
    }

    fn remove_member<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<(), TrainError>> {
        Box::pin(async move {
            let train = train_item(tenant.as_str(), self, train_id).ok_or(TrainError::NotFound)?;
            let mut members = lock(&self.members);
            let before = members.len();
            if train.archived
                && members
                    .iter()
                    .any(|(_, t, v, _)| t == train_id && v == service_version_id)
            {
                return Err(TrainError::Archived);
            }
            members.retain(|(_, t, v, _)| !(t == train_id && v == service_version_id));
            if members.len() == before {
                return Err(TrainError::NotFound);
            }
            Ok(())
        })
    }

    fn member_ids<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
    ) -> Fut<'a, Result<Vec<String>, TrainError>> {
        Box::pin(async move {
            train_item(tenant.as_str(), self, train_id).ok_or(TrainError::NotFound)?;
            let versions = lock(&self.versions);
            let mut ids: Vec<(String, String)> = lock(&self.members)
                .iter()
                .filter(|(_, t, _, _)| t == train_id)
                .filter_map(|(_, _, v, _)| {
                    versions
                        .iter()
                        .find(|(_, x)| x.id == *v)
                        .map(|(_, x)| (x.service_name.clone(), x.id.clone()))
                })
                .collect();
            ids.sort();
            Ok(ids.into_iter().map(|(_, id)| id).collect())
        })
    }

    fn version_trains<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_version_id: &'a str,
    ) -> Fut<'a, Result<Vec<TrainItem>, TrainError>> {
        Box::pin(async move {
            let known = lock(&self.versions)
                .iter()
                .any(|(t, v)| t == tenant.as_str() && v.id == service_version_id);
            if !known {
                return Err(TrainError::NotFound);
            }
            let mut found: Vec<TrainItem> = lock(&self.members)
                .iter()
                .filter(|(_, _, v, _)| v == service_version_id)
                .filter_map(|(_, t, _, _)| train_item(tenant.as_str(), self, t))
                .collect();
            found.sort_by(|a, b| (&a.start_date, &a.id).cmp(&(&b.start_date, &b.id)));
            Ok(found)
        })
    }

    fn milestones<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
    ) -> Fut<'a, Result<Vec<MilestoneItem>, TrainError>> {
        Box::pin(async move {
            train_item(tenant.as_str(), self, train_id).ok_or(TrainError::NotFound)?;
            Ok(self.milestones_of(train_id))
        })
    }

    fn put_milestone<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: MilestoneRecord,
    ) -> Fut<'a, Result<(MilestoneItem, bool), TrainError>> {
        Box::pin(async move {
            let train =
                train_item(tenant.as_str(), self, &record.train_id).ok_or(TrainError::NotFound)?;
            if train.archived {
                return Err(TrainError::Archived);
            }
            let mut rows = lock(&self.milestones);
            if let Some((_, m)) = rows
                .iter_mut()
                .find(|(_, m)| m.train_id == record.train_id && m.name == record.name)
            {
                if m.kind != record.kind || m.planned_date != record.planned_date {
                    m.kind = record.kind;
                    m.planned_date = record.planned_date;
                    m.updated_at = Some(record.at);
                }
                return Ok((m.clone(), false));
            }
            let item = MilestoneItem {
                id: format!("60000000-0000-4000-8000-{:012x}", rows.len() + 1),
                train_id: record.train_id,
                name: record.name,
                kind: record.kind,
                planned_date: record.planned_date,
                reached_at: None,
                created_at: record.at,
                created_by: record.actor,
                updated_at: None,
            };
            rows.push((tenant.to_string(), item.clone()));
            Ok((item, true))
        })
    }

    fn delete_milestone<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        name: &'a str,
    ) -> Fut<'a, Result<(), TrainError>> {
        Box::pin(async move {
            let train = train_item(tenant.as_str(), self, train_id).ok_or(TrainError::NotFound)?;
            let mut rows = lock(&self.milestones);
            if !rows
                .iter()
                .any(|(_, m)| m.train_id == train_id && m.name == name)
            {
                return Err(TrainError::NotFound);
            }
            if train.archived {
                return Err(TrainError::Archived);
            }
            rows.retain(|(_, m)| !(m.train_id == train_id && m.name == name));
            Ok(())
        })
    }

    fn set_reached<'a>(
        &'a self,
        tenant: &'a TenantId,
        train_id: &'a str,
        name: &'a str,
        expected: Option<SystemTime>,
        reached_at: SystemTime,
        at: SystemTime,
    ) -> Fut<'a, Result<MilestoneItem, TrainError>> {
        Box::pin(async move {
            let train = train_item(tenant.as_str(), self, train_id).ok_or(TrainError::NotFound)?;
            let mut rows = lock(&self.milestones);
            let (_, m) = rows
                .iter_mut()
                .find(|(_, m)| m.train_id == train_id && m.name == name)
                .ok_or(TrainError::NotFound)?;
            if train.archived {
                return Err(TrainError::Archived);
            }
            if m.reached_at != expected {
                return Err(TrainError::PreconditionFailed);
            }
            m.reached_at = Some(reached_at);
            m.updated_at = Some(at);
            Ok(m.clone())
        })
    }

    fn timeline<'a>(
        &'a self,
        tenant: &'a TenantId,
        query: &'a TimelineQuery,
    ) -> Fut<'a, Result<Vec<TimelineRow>, TrainError>> {
        Box::pin(async move {
            let mut trains: Vec<TrainItem> = lock(&self.trains)
                .iter()
                .filter(|(t, x)| {
                    t == tenant.as_str()
                        && (query.include_archived || !x.archived)
                        && x.start_date <= query.to
                        && x.end_date >= query.from
                        && query.project_id.as_ref().is_none_or(|p| *p == x.project_id)
                        && query.train_id.as_ref().is_none_or(|i| *i == x.id)
                        && query.service_id.as_ref().is_none_or(|s| {
                            lock(&self.members)
                                .iter()
                                .any(|(_, t, _, svc)| *t == x.id && svc == s)
                        })
                })
                .map(|(_, x)| x.clone())
                .collect();
            trains.sort_by(|a, b| (&a.start_date, &a.id).cmp(&(&b.start_date, &b.id)));
            trains.truncate(query.limit as usize + 1);
            let mut rows = Vec::new();
            for train in trains {
                let member_ids = self.member_ids(tenant, &train.id).await?;
                let overviews = StageEventRepository::overviews(self, tenant, &member_ids)
                    .await
                    .map_err(|_| TrainError::Unavailable)?;
                rows.push(TimelineRow {
                    milestones: self.milestones_of(&train.id),
                    windows: windows(&overviews, &member_ids),
                    train,
                });
            }
            Ok(rows)
        })
    }
}

impl InMemoryProjects {
    /// The milestones of a train, earliest planned date first.
    fn milestones_of(&self, train_id: &str) -> Vec<MilestoneItem> {
        let mut found: Vec<MilestoneItem> = lock(&self.milestones)
            .iter()
            .filter(|(_, m)| m.train_id == train_id)
            .map(|(_, m)| m.clone())
            .collect();
        found.sort_by(|a, b| (&a.planned_date, &a.id).cmp(&(&b.planned_date, &b.id)));
        found
    }
}

/// A key as the in-memory store keeps it: the plain secret stands in for the hash.
struct StoredKey {
    tenant: String,
    user_id: String,
    secret: String,
    item: ApiKeyItem,
}

impl InMemoryProjects {
    /// Registers the owner of keys, as a login would have recorded them.
    /// `key_id` and `key_role` are filled in when a key is authenticated.
    pub fn add_key_owner(&self, owner: KeyOwner) {
        lock(&self.key_owners).push(owner);
    }

    /// Changes the role on an owner's record, as a later login would.
    pub fn set_owner_role(&self, user_id: &str, role: tracersaurus_domain::Role) {
        for owner in lock(&self.key_owners).iter_mut() {
            if owner.user_id == user_id {
                owner.owner_role = role;
            }
        }
    }

    /// When the owner was last seen on a login.
    pub fn set_owner_seen(&self, user_id: &str, at: SystemTime) {
        for owner in lock(&self.key_owners).iter_mut() {
            if owner.user_id == user_id {
                owner.owner_seen_at = at;
            }
        }
    }

    /// The last use recorded for a key.
    pub fn key_last_used(&self, id: &str) -> Option<SystemTime> {
        lock(&self.api_keys)
            .iter()
            .find(|k| k.item.id == id)
            .and_then(|k| k.item.last_used_at)
    }
}

impl ApiKeyRepository for InMemoryProjects {
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: KeyRecord,
    ) -> Fut<'a, Result<ApiKeyItem, ApiKeyError>> {
        Box::pin(async move {
            let mut keys = lock(&self.api_keys);
            let active = keys
                .iter()
                .filter(|k| {
                    k.tenant == tenant.as_str()
                        && k.user_id == record.user_id
                        && k.item.revoked_at.is_none()
                        && k.item.expires_at > record.at
                })
                .count();
            if active >= record.max_active as usize {
                return Err(ApiKeyError::Invalid(vec![
                    tracersaurus_domain::FieldProblem {
                        pointer: "/".to_owned(),
                        message: format!("at most {} active API keys per user", record.max_active),
                    },
                ]));
            }
            let item = ApiKeyItem {
                prefix: tracersaurus_domain::key_prefix(&record.id),
                id: record.id,
                name: record.name,
                role: record.role,
                created_at: record.at,
                created_by: record.created_by,
                expires_at: record.expires_at,
                last_used_at: None,
                revoked_at: None,
            };
            keys.push(StoredKey {
                tenant: tenant.as_str().to_owned(),
                user_id: record.user_id,
                secret: record.secret,
                item: item.clone(),
            });
            Ok(item)
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        user_id: &'a str,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<ApiKeyItem>, ApiKeyError>> {
        Box::pin(async move {
            let mut items: Vec<ApiKeyItem> = lock(&self.api_keys)
                .iter()
                .filter(|k| k.tenant == tenant.as_str() && k.user_id == user_id)
                .map(|k| k.item.clone())
                .collect();
            let key =
                |i: &ApiKeyItem| (tracersaurus_domain::unix_micros(i.created_at), i.id.clone());
            items.sort_by_key(|i| std::cmp::Reverse(key(i)));
            let after = after.and_then(|(micros, id)| Some((micros.parse::<u64>().ok()?, id)));
            Ok(items
                .into_iter()
                .filter(|i| after.as_ref().is_none_or(|a| key(i) < *a))
                .take(limit as usize + 1)
                .collect())
        })
    }

    fn revoke<'a>(
        &'a self,
        tenant: &'a TenantId,
        user_id: &'a str,
        id: &'a str,
        at: SystemTime,
    ) -> Fut<'a, Result<(), ApiKeyError>> {
        Box::pin(async move {
            let mut keys = lock(&self.api_keys);
            let found = keys
                .iter_mut()
                .find(|k| k.tenant == tenant.as_str() && k.user_id == user_id && k.item.id == id)
                .ok_or(ApiKeyError::NotFound)?;
            found.item.revoked_at.get_or_insert(at);
            Ok(())
        })
    }

    fn authenticate<'a>(
        &'a self,
        id: &'a str,
        secret: &'a str,
        now: SystemTime,
    ) -> Fut<'a, Result<Option<KeyOwner>, ApiKeyError>> {
        Box::pin(async move {
            let mut keys = lock(&self.api_keys);
            let Some(key) = keys.iter_mut().find(|k| k.item.id == id) else {
                return Ok(None);
            };
            if key.secret != secret || key.item.revoked_at.is_some() || key.item.expires_at <= now {
                return Ok(None);
            }
            let owners = lock(&self.key_owners);
            let Some(owner) = owners
                .iter()
                .find(|o| o.user_id == key.user_id && o.tenant_id.as_str() == key.tenant)
            else {
                return Ok(None);
            };
            key.item.last_used_at = Some(now);
            Ok(Some(KeyOwner {
                key_id: key.item.id.clone(),
                key_role: key.item.role,
                ..owner.clone()
            }))
        })
    }
}

/// Keys that count up: `aaaaaaaaaaab`-style IDs and a secret of a repeated letter.
#[derive(Default)]
pub struct SequentialKeys(Mutex<u64>);

impl KeyGenerator for SequentialKeys {
    fn generate(&self) -> Result<(String, String), ApiKeyError> {
        let mut counter = lock(&self.0);
        *counter += 1;
        let id = tracersaurus_domain::base32(&counter.to_le_bytes())[..tracersaurus_domain::ID_LEN]
            .to_ascii_lowercase();
        let secret = tracersaurus_domain::base32(&[(*counter % 251) as u8 + 1; 32]);
        Ok((id, secret))
    }
}

impl ScheduleRepository for InMemoryProjects {
    fn scan<'a>(
        &'a self,
        tenant: &'a TenantId,
        scan: &'a ScheduleScan,
    ) -> Fut<'a, Result<Vec<SchedulePair>, ScheduleError>> {
        Box::pin(async move {
            let tenant = tenant.as_str();
            let projects: Vec<(String, String)> = lock(&self.rows)
                .iter()
                .filter(|(t, p)| t == tenant && !p.archived)
                .map(|(_, p)| (p.id.clone(), p.name.clone()))
                .collect();
            let services: Vec<ServiceItem> = lock(&self.services)
                .iter()
                .filter(|(t, s)| t == tenant && !s.archived)
                .map(|(_, s)| s.clone())
                .collect();
            let versions: Vec<VersionItem> = lock(&self.versions)
                .iter()
                .filter(|(t, v)| t == tenant && (scan.include_archived || !v.archived))
                .map(|(_, v)| v.clone())
                .collect();
            let mut pairs: Vec<SchedulePair> = Vec::new();
            for version in versions {
                let Some(service) = services.iter().find(|s| s.id == version.service_id) else {
                    continue;
                };
                let Some((_, project_name)) =
                    projects.iter().find(|(id, _)| *id == version.project_id)
                else {
                    continue;
                };
                if scan
                    .project_id
                    .as_ref()
                    .is_some_and(|p| *p != version.project_id)
                    || scan
                        .service_id
                        .as_ref()
                        .is_some_and(|s| *s != version.service_id)
                    || scan.version.as_ref().is_some_and(|v| *v != version.version)
                {
                    continue;
                }
                let events = self.events_of(tenant, &version.id);
                let stages = lock(&self.stages)
                    .get(&version.project_id)
                    .cloned()
                    .unwrap_or_default();
                for stage in stages.iter().filter(|s| !s.archived) {
                    if scan.stage_id.as_ref().is_some_and(|id| *id != stage.id) {
                        continue;
                    }
                    let own: Vec<_> = events.iter().filter(|e| e.stage_id == stage.id).collect();
                    if own.is_empty() {
                        continue;
                    }
                    pairs.push(SchedulePair {
                        service_version_id: version.id.clone(),
                        service_id: service.id.clone(),
                        service_name: service.name.clone(),
                        project_id: version.project_id.clone(),
                        project_name: project_name.clone(),
                        version: version.version.clone(),
                        archived: version.archived,
                        stage_id: stage.id.clone(),
                        stage_name: stage.name.clone(),
                        release_of_record: stage.release_of_record,
                        events: own.iter().map(|e| e.facts()).collect(),
                    });
                }
            }
            pairs.truncate(scan.max_pairs + 1);
            Ok(pairs)
        })
    }
}

impl StagingBoardRepository for InMemoryProjects {
    fn page<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a BoardQuery,
    ) -> Fut<'a, Result<BoardData, BoardError>> {
        Box::pin(async move {
            if !self.has_project(tenant, project_id) {
                return Err(BoardError::NotFound);
            }
            let mut services: Vec<ServiceItem> = lock(&self.services)
                .iter()
                .filter(|(t, s)| t == tenant.as_str() && s.project_id == project_id)
                .map(|(_, s)| s.clone())
                .collect();
            // With `as_of`, the service and stage of every publication then.
            let published: Vec<(String, String)> = query.as_of.map_or_else(Vec::new, |time| {
                self.published(tenant.as_str(), project_id, time)
            });
            services.retain(|s| !s.archived || published.iter().any(|(id, _)| *id == s.id));
            services.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
            let services: Vec<BoardService> = services
                .into_iter()
                .filter(|s| {
                    query
                        .after
                        .as_ref()
                        .is_none_or(|(name, id)| (&s.name, &s.id) > (name, id))
                })
                .take(query.limit as usize + 1)
                .map(|s| BoardService {
                    rules: lock(&self.rules)
                        .get(&s.id)
                        .map(|(_, rules)| rules.clone())
                        .unwrap_or_default(),
                    id: s.id,
                    name: s.name,
                })
                .collect();
            let page: Vec<&str> = services
                .iter()
                .take(query.limit as usize)
                .map(|s| s.id.as_str())
                .collect();
            let versions: Vec<VersionItem> = lock(&self.versions)
                .iter()
                .filter(|(t, v)| {
                    t == tenant.as_str()
                        && page.contains(&v.service_id.as_str())
                        && (query.as_of.is_some() || query.include_archived || !v.archived)
                })
                .map(|(_, v)| v.clone())
                .collect();
            let versions = versions
                .into_iter()
                .map(|v| BoardVersion {
                    events: self
                        .events_of(tenant.as_str(), &v.id)
                        .iter()
                        .map(|e| BoardEvent {
                            stage_id: e.stage_id.clone(),
                            facts: e.facts(),
                        })
                        .collect(),
                    id: v.id,
                    service_id: v.service_id,
                    version: v.version,
                })
                .collect();
            let past_stages = lock(&self.stages)
                .get(project_id)
                .into_iter()
                .flatten()
                .filter(|s| s.archived && published.iter().any(|(_, id)| *id == s.id))
                .map(|s| s.id.clone())
                .collect();
            Ok(BoardData {
                services,
                versions,
                past_stages,
            })
        })
    }
}

impl InMemoryProjects {
    /// The deliveries of a new event, as the database stores them with it.
    fn deliver(&self, tenant: &str, event: &StageEventItem, superseded: Option<EventKind>) {
        let Some(event_type) = WebhookEventType::of(event.kind, superseded) else {
            return;
        };
        let webhooks = lock(&self.webhooks);
        let mut deliveries = lock(&self.deliveries);
        for (_, webhook, _) in webhooks.iter().filter(|(t, w, _)| {
            t == tenant
                && w.project_id == event.project_id
                && w.active
                && w.events.contains(&event_type)
        }) {
            let waiting = deliveries
                .iter()
                .filter(|(_, w, d)| w == &webhook.id && d.state == DeliveryState::Waiting)
                .count();
            let full = waiting >= WAITING_DELIVERIES_MAX;
            let delivery = DeliveryItem {
                id: format!("60000000-0000-4000-8000-{:012x}", deliveries.len() + 1),
                event_type,
                stage_event_id: event.id.clone(),
                state: if full {
                    DeliveryState::Failed
                } else {
                    DeliveryState::Waiting
                },
                attempts: 0,
                last_status_code: None,
                last_error: full.then_some(DeliveryFailure::QueueFull),
                created_at: event.recorded_at,
                finished_at: full.then_some(event.recorded_at),
            };
            deliveries.push((tenant.to_owned(), webhook.id.clone(), delivery));
        }
    }

    fn archived_flag(&self, tenant: &TenantId, project_id: &str) -> Option<bool> {
        lock(&self.rows)
            .iter()
            .find(|(t, p)| t == tenant.as_str() && p.id == project_id)
            .map(|(_, p)| p.archived)
    }
}

impl WebhookRepository for InMemoryProjects {
    fn project_archived<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
    ) -> Fut<'a, Result<Option<bool>, WebhookError>> {
        Box::pin(async move { Ok(self.archived_flag(tenant, project_id)) })
    }

    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: WebhookRecord,
    ) -> Fut<'a, Result<WebhookItem, WebhookError>> {
        Box::pin(async move {
            let mut all = lock(&self.webhooks);
            let of_project = || {
                all.iter()
                    .filter(|(t, w, _)| t == tenant.as_str() && w.project_id == record.project_id)
            };
            if of_project().count() >= WEBHOOKS_PER_PROJECT_MAX {
                return Err(WebhookError::TooMany);
            }
            if of_project().any(|(_, w, _)| w.name == record.name) {
                return Err(WebhookError::NameTaken);
            }
            let item = WebhookItem {
                id: format!("50000000-0000-4000-8000-{:012x}", all.len() + 1),
                project_id: record.project_id,
                name: record.name,
                host: record.address.host_and_port(),
                events: record.events,
                active: record.active,
                paused_at: None,
                created_at: record.at,
                created_by: record.actor,
                updated_at: None,
            };
            all.push((
                tenant.to_string(),
                item.clone(),
                record.address.url().to_owned(),
            ));
            Ok(item)
        })
    }

    fn get<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<WebhookItem>, WebhookError>> {
        Box::pin(async move {
            Ok(lock(&self.webhooks)
                .iter()
                .find(|(t, w, _)| t == tenant.as_str() && w.id == id)
                .map(|(_, w, _)| w.clone()))
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<WebhookItem>, WebhookError>> {
        Box::pin(async move {
            if !self.has_project(tenant, project_id) {
                return Err(WebhookError::NotFound);
            }
            let mut found: Vec<WebhookItem> = lock(&self.webhooks)
                .iter()
                .filter(|(t, w, _)| t == tenant.as_str() && w.project_id == project_id)
                .map(|(_, w, _)| w.clone())
                .filter(|w| {
                    after.as_ref().is_none_or(|(name, id)| {
                        (w.name.as_str(), w.id.as_str()) > (name.as_str(), id.as_str())
                    })
                })
                .collect();
            found.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
            found.truncate(limit as usize + 1);
            Ok(found)
        })
    }

    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
        expected_etag: &'a str,
        change: WebhookChange,
    ) -> Fut<'a, Result<WebhookItem, WebhookError>> {
        Box::pin(async move {
            let mut all = lock(&self.webhooks);
            let position = all
                .iter()
                .position(|(t, w, _)| t == tenant.as_str() && w.id == id)
                .ok_or(WebhookError::NotFound)?;
            if all[position].1.etag() != expected_etag {
                return Err(WebhookError::PreconditionFailed);
            }
            let project = all[position].1.project_id.clone();
            if let Some(name) = &change.name
                && all.iter().any(|(t, w, _)| {
                    t == tenant.as_str() && w.project_id == project && w.id != id && &w.name == name
                })
            {
                return Err(WebhookError::NameTaken);
            }
            let (_, webhook, url) = &mut all[position];
            if let Some(name) = change.name {
                webhook.name = name;
            }
            if let Some(address) = change.address {
                webhook.host = address.host_and_port();
                address.url().clone_into(url);
            }
            if let Some(events) = change.events {
                webhook.events = events;
            }
            if let Some(active) = change.active {
                webhook.active = active;
                if active {
                    webhook.paused_at = None;
                }
            }
            webhook.updated_at = Some(change.at);
            Ok(webhook.clone())
        })
    }

    fn delete<'a>(
        &'a self,
        tenant: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<(), WebhookError>> {
        Box::pin(async move {
            let mut all = lock(&self.webhooks);
            let position = all
                .iter()
                .position(|(t, w, _)| t == tenant.as_str() && w.id == id)
                .ok_or(WebhookError::NotFound)?;
            all.remove(position);
            lock(&self.deliveries).retain(|(_, w, _)| w != id);
            Ok(())
        })
    }

    fn deliveries<'a>(
        &'a self,
        tenant: &'a TenantId,
        webhook_id: &'a str,
        since: std::time::SystemTime,
        after: Option<(u64, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<DeliveryItem>, WebhookError>> {
        Box::pin(async move {
            let key =
                |d: &DeliveryItem| (tracersaurus_domain::unix_micros(d.created_at), d.id.clone());
            let mut found: Vec<DeliveryItem> = lock(&self.deliveries)
                .iter()
                .filter(|(t, w, d)| {
                    t == tenant.as_str() && w == webhook_id && d.created_at >= since
                })
                .map(|(_, _, d)| d.clone())
                .filter(|d| after.as_ref().is_none_or(|a| key(d) < (a.0, a.1.clone())))
                .collect();
            found.sort_by_key(|d| std::cmp::Reverse(key(d)));
            found.truncate(limit as usize + 1);
            Ok(found)
        })
    }
}
