//! Infrastructure layer: implementations of the application ports (database,
//! SBOM parsers and the system clock). Depends on `application` and `domain`;
//! adapters never depend on it, only composition roots do
//! (`scripts/check-layers.sh`).

mod api_keys;
mod audit;
mod clock;
pub mod db;
mod dependencies;
mod dependency_graph;
mod dependents;
mod history;
pub mod jwt;
mod package_search;
mod packages;
mod projects;
mod quotas;
mod releases;
mod retention;
mod sbom_cyclonedx;
#[cfg(test)]
mod sbom_hostile;
mod sbom_spdx;
mod sbom_worker;
mod sboms;
mod schedule;
mod services;
mod sprints;
mod sqltime;
mod stage_events;
mod stage_rules;
mod stages;
mod staging_board;
mod tenants;
mod trains;
mod users;
mod versions;
mod webhooks;

pub use api_keys::{OsKeyGenerator, PgApiKeyRepository};
pub use audit::TracingAuditLog;
pub use clock::SystemClock;
pub use dependencies::PgDependencyRepository;
pub use dependency_graph::PgGraphRepository;
pub use dependents::PgDependentRepository;
pub use history::PgHistoryRepository;
pub use package_search::PgPackageSearchRepository;
pub use packages::PgPackageRepository;
pub use projects::PgProjectRepository;
pub use quotas::PgQuotaUsage;
pub use releases::PgReleaseRepository;
pub use retention::{ChangeLogRetention, RetentionSchedule, RetentionStats};
pub use sbom_cyclonedx::{ParseError, ParsedComponent, ParsedSbom, parse_cyclonedx};
pub use sbom_spdx::parse_spdx;
pub use sbom_worker::{ClaimedJob, Outcome, SbomWorker, WorkerStats};
pub use sboms::PgSbomRepository;
pub use schedule::PgScheduleRepository;
pub use services::PgServiceRepository;
pub use sprints::PgSprintRepository;
pub use stage_events::PgStageEventRepository;
pub use stage_rules::PgStageRuleRepository;
pub use stages::PgStageRepository;
pub use staging_board::PgStagingBoardRepository;
pub use tenants::PgTenantRepository;
pub use trains::PgTrainRepository;
pub use users::PgUserDirectory;
pub use versions::PgVersionRepository;
pub use webhooks::PgWebhookRepository;
