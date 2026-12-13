//! Infrastructure layer: implementations of the application ports (database,
//! SBOM parsers and the system clock). Depends on `application` and `domain`;
//! adapters never depend on it, only composition roots do
//! (`scripts/check-layers.sh`).

mod audit;
mod clock;
pub mod db;
pub mod jwt;
mod projects;
mod services;
mod sqltime;
mod stages;
mod tenants;
mod users;

pub use audit::TracingAuditLog;
pub use clock::SystemClock;
pub use projects::PgProjectRepository;
pub use services::PgServiceRepository;
pub use stages::PgStageRepository;
pub use tenants::PgTenantRepository;
pub use users::PgUserDirectory;
