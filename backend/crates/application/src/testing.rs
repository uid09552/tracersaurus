//! Test doubles for the ports, shared by the tests of this crate and the
//! adapters. Not used by the service itself.

use std::{collections::HashMap, sync::Mutex, time::SystemTime};

use tracersaurus_domain::TenantId;

use crate::projects::{
    CreatedProject, LabelUsage, Project, ProjectChange, ProjectError, ProjectQuery, ProjectRecord,
    ProjectRepository, SortField, Stage,
};
use crate::services::{
    ServiceChange, ServiceError, ServiceItem, ServiceQuery, ServiceRecord, ServiceRepository,
};
use crate::stage_rules::{RuleInput, RulesState, StageRuleError, StageRuleRepository};
use crate::stages::{
    StageChange, StageError, StageItem, StageRepository, check_create, check_reorder, check_update,
    in_order,
};
use crate::versions::{
    Lookup, VersionChange, VersionError, VersionItem, VersionQuery, VersionRecord,
    VersionRepository, VersionSort,
};

type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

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
}

impl InMemoryProjects {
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
                        && !p.archived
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
            let (project_id, service_name) = lock(&self.services)
                .iter()
                .find(|(t, s)| t == tenant.as_str() && s.id == record.service_id)
                .map(|(_, s)| (s.project_id.clone(), s.name.clone()))
                .ok_or(VersionError::NotFound)?;
            let mut rows = lock(&self.versions);
            if rows
                .iter()
                .any(|(_, v)| v.service_id == record.service_id && v.version == record.version)
            {
                return Err(VersionError::Conflict);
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
            Ok(lock(&self.versions)
                .iter()
                .find(|(t, v)| t == tenant.as_str() && v.id == id)
                .map(|(_, v)| v.clone()))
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
