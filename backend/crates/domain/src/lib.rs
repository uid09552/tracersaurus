//! Domain layer: entities, value types and rules.
//!
//! No framework dependencies (no axum, tokio, diesel or clap); the build fails
//! if one is added (`scripts/check-layers.sh`).

mod role;
mod tenant;
mod version;

pub use role::Role;
pub use tenant::{
    DEV_TENANT_NAME, TenantDisplayName, TenantDisplayNameError, TenantId, TenantIdError,
    TenantName, TenantNameError,
};
pub use version::{VersionString, VersionStringError};
