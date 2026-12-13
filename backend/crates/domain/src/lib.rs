//! Domain layer: entities, value types and rules.
//!
//! No framework dependencies (no axum, tokio, diesel or clap); the build fails
//! if one is added (`scripts/check-layers.sh`).

mod version;

pub use version::{VersionString, VersionStringError};
