//! Infrastructure layer: implementations of the application ports (database,
//! SBOM parsers and the system clock). Depends on `application` and `domain`;
//! adapters never depend on it, only composition roots do
//! (`scripts/check-layers.sh`).

mod clock;
pub mod db;

pub use clock::SystemClock;
