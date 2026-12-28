//! An archived project is read-only (REQ-PROJ-011): every use case that writes
//! below a project asks here first and refuses with [`ARCHIVED_PROJECT`].
//! Restoring and deleting the project itself are not writes below it.

use std::{future::Future, pin::Pin};

use tracersaurus_domain::TenantId;

/// Why a write below an archived project is refused (409).
pub const ARCHIVED_PROJECT: &str = "the project is archived; restore it first";

/// What a write is aimed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner<'a> {
    Project(&'a str),
    Service(&'a str),
    Version(&'a str),
    Train(&'a str),
    Webhook(&'a str),
}

/// The store could not be reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unreachable;

/// Every repository that writes below a project answers this.
pub trait ArchivedProjects: Send + Sync {
    /// Whether `owner` is in the tenant and its project is archived. `false`
    /// for an unknown one, so the write that follows answers 404.
    fn in_archived_project<'a>(
        &'a self,
        tenant: &'a TenantId,
        owner: Owner<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<bool, Unreachable>> + Send + 'a>>;
}
