# Requirements: stages and release-of-record (STAGE)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/stages.feature](features/stages.feature)
* Sources: README "Stages per project", [ADR 0001](../decisions/0001-domain-model.md) B1, [glossary](00-glossary.md) (Stage, Stage order, Release-of-record stage), operations `listStages`, `createStage`, `updateStage`, `reorderStages`

| ID | Requirement |
| --- | --- |
| REQ-STAGE-001 | `listStages` returns a project's active stages in stage order, each with its ID, name, position and `releaseOfRecord`. |
| REQ-STAGE-002 | A `user` adds a stage to a project (201). A project has at most 20 active stages (a 21st gets 422), and stage names are unique within a project (409). |
| REQ-STAGE-003 | Renaming a stage keeps its ID; its stage events and stage rules are unchanged. |
| REQ-STAGE-004 | `reorderStages` sets the order of all active stages at once. A list that leaves out an active stage, repeats one, or names a stage of another project gets 422. Stage order is not enforced on stage events. |
| REQ-STAGE-005 | Exactly one active stage per project is the release-of-record stage. Setting `releaseOfRecord` on another stage moves the flag; the release time of every service version in the project is then taken from the new stage, including for past releases. |
| REQ-STAGE-006 | Archiving the release-of-record stage gets 409 until the flag has moved. |
| REQ-STAGE-007 | An archived stage keeps its stage events. It is left out of `listStages`, the staging board and new stage events (422 when an event names it). |
| REQ-STAGE-008 | The UI offers a `user` "Delete" on a stage. It asks for confirmation and archives the stage (REQ-STAGE-007). |
