//! Test doubles for the ports, shared by the tests of this crate and the
//! adapters. Not used by the service itself.

use std::{collections::HashMap, sync::Mutex};

use tracersaurus_domain::TenantId;

use crate::projects::{
    CreatedProject, LabelUsage, Project, ProjectChange, ProjectError, ProjectQuery, ProjectRecord,
    ProjectRepository, SortField, Stage,
};

type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

/// Projects in memory, tenant-scoped like the database: another tenant's
/// project is never found, by name or by ID.
#[derive(Default)]
pub struct InMemoryProjects {
    rows: Mutex<Vec<(String, Project)>>,
    stages: Mutex<HashMap<String, Vec<Stage>>>,
}

impl InMemoryProjects {
    /// The stages of a project, in order.
    pub fn stages_of(&self, project_id: &str) -> Vec<Stage> {
        self.stages
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(project_id)
            .cloned()
            .unwrap_or_default()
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
                created_by: record.actor,
                updated_at: None,
            };
            let last = record.stages.len().saturating_sub(1);
            let stages: Vec<Stage> = record
                .stages
                .into_iter()
                .enumerate()
                .map(|(i, name)| Stage {
                    id: format!("10000000-0000-4000-8000-{:012x}", rows.len() * 100 + i),
                    name,
                    position: i32::try_from(i).unwrap_or(i32::MAX),
                    release_of_record: i == last,
                })
                .collect();
            rows.push((tenant.to_string(), project.clone()));
            self.stages
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(id, stages.clone());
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
