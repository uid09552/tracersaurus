//! Infrastructure layer: implementations of the application ports (database,
//! SBOM parsers and the system clock). Depends on `application` and `domain`;
//! adapters never depend on it, only composition roots do
//! (`scripts/check-layers.sh`).

mod audit;
mod clock;
pub mod db;
mod tenants;

pub use audit::TracingAuditLog;
pub use clock::SystemClock;
pub use tenants::PgTenantRepository;
