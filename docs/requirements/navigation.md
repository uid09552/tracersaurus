# Requirements: app navigation (NAV)

* **Status:** Approved.
* **Approver:** uid09552, 2026-12-18.
* **Task:** Navigation consolidation.
* **Scenarios:** [features/navigation.feature](features/navigation.feature)
* **Sources:** [DESIGN.md](../../DESIGN.md), [navigation design](../designs/navigation-consolidation.md)

| ID | Requirement |
| --- | --- |
| REQ-NAV-001 | The app shell groups Projects and Services under Workspace and Releases and Calendar under Release Management, while Dashboard and Search remain direct sidebar links. Selecting a nested link navigates to its existing route and indicates the active child and category. Categories support keyboard activation; Escape closes a collapsed category dropdown and restores focus to its category. Existing URLs and page-level navigation remain unchanged. |
