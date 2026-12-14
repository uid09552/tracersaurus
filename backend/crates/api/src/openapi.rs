//! The API as the code documents it, for the drift check against
//! `api/openapi.yaml` (task T1.7, `tests/openapi_drift.rs`). The contract is the
//! source of truth; this document never replaces it. Add each handler to
//! `paths` and its types to `schemas` when it is written.

use utoipa::OpenApi;

use crate::{
    api_keys::{ApiKeyCreate, ApiKeyCreated, ApiKeyPage, ApiKeyView},
    auth::{Me, TenantView},
    projects::{
        Actor, Audit, LabelPage, LabelUsageView, ProjectCreate, ProjectPage, ProjectUpdate,
        ProjectView,
    },
    schedule::{ScheduleEntryView, SchedulePageView},
    services::{ServiceCreate, ServicePage, ServiceUpdate, ServiceView},
    stage_events::{StageEventCreate, StageEventPage, StageEventView},
    stage_rules::{StageRuleItem, StageRulesBody},
    stages::{StageCreate, StageList, StageOrder, StageUpdate, StageView},
    staging::{CellView, PlannedView, ReleasedView, RowView, StagingBoardView},
    trains::{
        MilestoneList, MilestonePutBody, MilestoneReachedBody, MilestoneView, StageWindowView,
        TimelineTrainView, TimelineView, TrainList, TrainMembers, TrainPage, TrainPutBody,
        TrainUpdateBody, TrainView,
    },
    versions::{StageStatusView, VersionPage, VersionPutBody, VersionUpdateBody, VersionView},
};

#[derive(OpenApi)]
#[openapi(
    paths(
        crate::auth::me,
        crate::projects::create_project,
        crate::projects::get_project,
        crate::projects::update_project,
        crate::projects::list_projects,
        crate::projects::list_labels,
        crate::stages::list_stages,
        crate::stages::create_stage,
        crate::stages::update_stage,
        crate::stages::reorder_stages,
        crate::services::create_service,
        crate::services::get_service,
        crate::services::update_service,
        crate::services::list_services,
        crate::versions::put_version,
        crate::versions::get_version,
        crate::versions::update_version,
        crate::versions::list_versions,
        crate::stage_rules::get_stage_rules,
        crate::stage_rules::set_stage_rules,
        crate::stage_events::record_event,
        crate::stage_events::list_events,
        crate::schedule::get_schedule,
        crate::api_keys::list_api_keys,
        crate::api_keys::create_api_key,
        crate::api_keys::revoke_api_key,
        crate::staging::get_staging_board,
        crate::trains::list_trains,
        crate::trains::put_train,
        crate::trains::get_train,
        crate::trains::update_train,
        crate::trains::list_train_members,
        crate::trains::add_train_member,
        crate::trains::remove_train_member,
        crate::trains::list_version_trains,
        crate::trains::list_milestones,
        crate::trains::put_milestone,
        crate::trains::delete_milestone,
        crate::trains::record_milestone_reached,
        crate::trains::get_timeline
    ),
    components(schemas(
        Me,
        TenantView,
        Actor,
        Audit,
        ProjectCreate,
        ProjectUpdate,
        ProjectView,
        ProjectPage,
        LabelPage,
        LabelUsageView,
        StageView,
        StageList,
        StageCreate,
        StageUpdate,
        StageOrder,
        ServiceCreate,
        ServiceUpdate,
        ServiceView,
        ServicePage,
        StageRuleItem,
        StageRulesBody,
        VersionView,
        VersionPage,
        VersionPutBody,
        VersionUpdateBody,
        StageStatusView,
        StageEventView,
        StageEventCreate,
        StageEventPage,
        ScheduleEntryView,
        SchedulePageView,
        ApiKeyView,
        ApiKeyCreate,
        ApiKeyCreated,
        ApiKeyPage,
        StagingBoardView,
        RowView,
        CellView,
        ReleasedView,
        PlannedView,
        TrainView,
        TrainPutBody,
        TrainUpdateBody,
        TrainPage,
        TrainList,
        TrainMembers,
        MilestoneView,
        MilestonePutBody,
        MilestoneReachedBody,
        MilestoneList,
        StageWindowView,
        TimelineTrainView,
        TimelineView
    ))
)]
struct ApiDoc;

/// The OpenAPI document of the operations documented in code so far.
pub fn document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}
