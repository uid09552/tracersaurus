//! Application layer: use cases and the ports they need.
//!
//! Depends only on `domain`. No HTTP, CLI or database types; adapters and
//! infrastructure depend on this crate, never the other way round
//! (`scripts/check-layers.sh`).

pub mod acting;
pub mod api_keys;
pub mod auth;
pub mod dependencies;
pub mod dependency_graph;
pub mod dependents;
pub mod history;
pub mod package_search;
pub mod package_tags;
pub mod packages;
pub mod ports;
pub mod projects;
pub mod quotas;
pub mod read_only;
pub mod release_overview;
pub mod releases;
pub mod sboms;
pub mod schedule;
pub mod services;
pub mod sprints;
pub mod stage_events;
pub mod stage_rules;
pub mod stages;
pub mod staging_board;
pub mod tenants;
pub mod testing;
pub mod trains;
pub mod versions;
pub mod webhook_delivery;
#[cfg(test)]
mod webhook_delivery_tests;
pub mod webhooks;

#[cfg(test)]
mod api_keys_tests;
#[cfg(test)]
mod dependencies_tests;
#[cfg(test)]
mod dependents_tests;
#[cfg(test)]
mod package_search_tests;
#[cfg(test)]
mod packages_tests;
#[cfg(test)]
mod projects_tests;
#[cfg(test)]
mod release_overview_tests;
#[cfg(test)]
mod releases_tests;
#[cfg(test)]
mod sboms_tests;
#[cfg(test)]
mod sprints_tests;
#[cfg(test)]
mod stage_events_tests;
#[cfg(test)]
mod stage_rules_tests;
#[cfg(test)]
mod trains_tests;

#[cfg(test)]
mod schedule_tests;
#[cfg(test)]
mod services_tests;
#[cfg(test)]
mod stages_tests;
#[cfg(test)]
mod staging_board_tests;
#[cfg(test)]
mod versions_tests;
#[cfg(test)]
mod webhooks_tests;
