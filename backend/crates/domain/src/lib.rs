//! Domain layer: entities, value types and rules.
//!
//! No framework dependencies (no axum, tokio, diesel or clap); the build fails
//! if one is added (`scripts/check-layers.sh`).

mod api_key;
mod project;
mod purl;
#[cfg(test)]
mod purl_tests;
mod release;
mod role;
mod schedule;
mod service;
#[cfg(test)]
mod service_tests;
mod sprints;
#[cfg(test)]
mod sprints_tests;
mod stage_state;
mod tenant;
mod time;
mod version;
mod version_order;
mod version_rule;
#[cfg(test)]
mod version_rule_tests;
mod webhook;
#[cfg(test)]
mod webhook_tests;

pub use api_key::{
    ID_LEN, KEY_PREFIX, SECRET_LEN, base32, format_api_key, key_prefix, parse_api_key,
};
pub use project::{FieldProblem, check_description, check_labels, check_name, stage_names};
pub use purl::{PackageIdentity, Purl, PurlError, fallback_key, package_identity};
pub use release::{
    Comparison, LinkState, ReleaseStage, ReleaseStatus, is_due_soon, link_state, next_stage,
    release_status,
};
pub use role::Role;
pub use schedule::{is_late, planned_date, utc_date};
pub use service::{check_purl, check_tags};
pub use sprints::{SprintError, SprintSchedule, SprintSegment};
pub use stage_state::{
    EventFacts, EventKind, Publication, StageState, StageStatus, alternates, derive_status,
    is_date, publications, published_at,
};
pub use tenant::{
    DEV_TENANT_NAME, TenantDisplayName, TenantDisplayNameError, TenantId, TenantIdError,
    TenantName, TenantNameError,
};
pub use time::{NOT_A_TIME, days_between, parse_rfc3339, rfc3339, truncate_to_micros, unix_micros};
pub use version::{VersionString, VersionStringError};
pub use version_order::{
    SortKey, compare_order, compare_total, latest_version, sort_key, sort_versions,
};
pub use version_rule::{VersionRule, VersionRuleError};
pub use webhook::{
    AddressClass, DeliveryFailure, WebhookAddress, WebhookEventType, WebhookPolicy, address_class,
};
