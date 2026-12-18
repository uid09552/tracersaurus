# Navigation consolidation

* **Status:** Approved. Approver: uid09552, 2026-12-18.
* **Date:** 2026-12-18
* **Input:** Request to reduce navigation clutter in the UI.
* **Related:** [DESIGN.md](../../DESIGN.md), [glossary](../requirements/00-glossary.md), [security.md](../guardrails/security.md)

## 1. Problem

The app shell exposes six separate sidebar links: Dashboard, Projects, Releases,
Calendar, Search and Services. The Siemens iX sidebar is collapsed by default,
so those links initially appear as icons without labels. Several destinations
are related: Projects and Services are workspace views; Releases and Calendar
are release-management views.

Playwright inspection confirmed that the current sidebar has six root items at
desktop and compact widths. The app already uses Siemens iX menu categories for
expandable groups; no new dependency is needed.

## 2. Goals and non-goals

**Goals**

* Reduce the number of root-level sidebar entries from six to four.
* Keep Dashboard and Search as direct links.
* Group Projects and Services under **Workspace**.
* Group Releases and Calendar under **Release Management**.
* Keep every existing route, URL, authorization rule and page-level tab intact.
* Preserve active-route indication for direct and nested routes.
* Update the canonical shell description in `DESIGN.md` to match this structure,
  after a person approves the exact wording.

**Non-goals**

* Removing or changing the tabs inside Calendar or Search.
* Changing routes, page content, permissions, project selection or URL state.
* Changing the app header, profile menu or default collapsed/expanded state.
* Changing any API, data model, Service, Service version, Release, Stage or SBOM
  component behavior.

## 3. Proposed behavior

Root sidebar entries, in order:

1. Dashboard (`/`)
2. Workspace category
   * Projects (`/projects`)
   * Services (`/services`)
3. Release Management category
   * Releases (`/releases`)
   * Calendar (`/calendar`)
4. Search (`/search`)

Selecting a category reveals its child links. In the collapsed sidebar, keyboard
or pointer activation opens the category dropdown; in the expanded sidebar it
reveals the nested links. The iX category handles focus movement and Escape.
When a child route is active, the child and its parent category show the active
state. An active child also makes its category's children visible when the
sidebar is expanded.

The route-to-item mapping is:

| Item | Active route |
| --- | --- |
| Dashboard | `/` only |
| Projects | `/projects` and all `/projects/**` routes |
| Services | `/services` and its descendants |
| Releases | `/releases` and its descendants |
| Calendar | `/calendar` and its descendants |
| Search | `/search` and its descendants |

All destinations remain directly addressable by URL.

This uses `ix-menu-category` and `ix-menu-item` from the existing Siemens iX
standalone entry point. No custom collapsible menu behavior is introduced.

### Proposed `DESIGN.md` change (not applied)

Replace the current app-shell side-menu bullet with:

> a side menu on the left (`ix-menu`): Dashboard; an expandable Workspace
> category (Projects, Services); an expandable Release Management category
> (Releases, Calendar); and Search. The active item is marked active. The menu
> collapses to icons and expands on demand.

This reconciles the current code's six routes with the canonical UI guide. The
change to `DESIGN.md` is protected and is not included in this draft's edits.

## 4. Data model and API

No data model, API specification, database, or tenant-isolation changes.

## 5. Requirement and scenarios

### REQ-NAV-001

The app shell groups Projects and Services under Workspace and Releases and
Calendar under Release Management, while Dashboard and Search remain direct
sidebar links. Selecting a nested link navigates to its existing route and
indicates the active child and category. Existing URLs and page-level
navigation remain unchanged. Categories support keyboard activation; Escape
closes a collapsed category dropdown and restores focus to its category.

```gherkin
@REQ-NAV-001 @ui
Scenario: Navigate to a workspace view from its category
  Given the app shell is open
  When I expand "Workspace" and select "Services"
  Then the browser navigates to "/services"
  And "Services" and "Workspace" are shown as active

@REQ-NAV-001 @ui
Scenario: A deep project route keeps its navigation context
  Given I open a project service version URL
  Then "Projects" and "Workspace" are shown as active

@REQ-NAV-001 @ui
Scenario: Release pages share one navigation category
  Given the app shell is open
  When I expand "Release Management" and select "Calendar"
  Then the browser navigates to "/calendar"
  And "Calendar" and "Release Management" are shown as active

@REQ-NAV-001 @ui
Scenario: A collapsed category supports keyboard navigation
  Given the sidebar is collapsed
  When I focus "Workspace" and press Enter
  Then focus moves to its first child, "Projects"
  When I press Escape
  Then the category closes and focus returns to "Workspace"
```

## 6. Security and accessibility

No security boundary or authorization behavior changes. Menu destinations are
static application routes; no untrusted URL is introduced. Existing server-side
role and tenant checks remain authoritative.

The categories and child links use Siemens iX keyboard interaction and accessible
names. The acceptance checks are:

* With the sidebar expanded, Tab reaches the categories and child links; Enter
  or Space toggles a focused category, and the next Tab reaches its first child.
* With the sidebar collapsed, Enter or Space on a category opens its dropdown
  and moves focus to the first child. Escape closes the dropdown and returns
  focus to its category.
* Opening a deep project URL marks Projects and Workspace active and shows the
  active child when the sidebar is expanded.
* Existing axe checks pass at desktop and compact widths. Active state is not
  conveyed by color alone.

OWASP applicability: **A01 Broken access control** applies because navigation
must not be treated as authorization; server-side role and tenant checks remain
authoritative for every route. **A02 Misconfiguration** applies to secure,
accessible UI defaults; this change adds no endpoint, origin or external asset.

## 7. Alternatives

* **Keep all six links at the root.** Rejected because it leaves the current
  sidebar density and related destinations ungrouped.
* **Remove Calendar or Services from the shell.** Rejected because each is a
  distinct existing route and hiding it would make navigation less discoverable.
* **Change or remove page-level tabs.** Deferred; that is a separate behavior
  change, and the Calendar redesign draft explicitly excludes shell changes.
* **Add a new navigation library or custom menu framework.** Rejected; Siemens
  iX already supplies `ix-menu-category`.

## 8. Verification after approval

* First add failing component and Playwright tests for the four root entries,
  category membership, route-to-item mapping, active category state, direct URLs
  and keyboard interaction.
* Then implement the menu grouping with the existing iX components.
* Run focused shell tests, Playwright shell/accessibility tests, frontend format,
  lint and production build. Run `make verify` as the repository gate.
* No golden dataset or API tests apply.

## 9. Goldfish review resolutions

* **Approval gate:** uid09552 approved the exact grouping and scenarios on
  2026-12-18. The requirement and scenarios are recorded in
  [navigation.md](../requirements/navigation.md) and
  [navigation.feature](../requirements/features/navigation.feature).
* **Canonical UI guide:** the approved replacement wording for the app-shell
  menu above is recorded in `DESIGN.md`.
* **Route and active state:** specified exact route prefixes and the native iX
  category behavior: the category is active when a child is active and expands
  automatically in the expanded menu.
* **Accessibility:** added keyboard interaction, focus restoration, compact
  menu, active-state and axe acceptance checks.
* **Security applicability:** named OWASP A01 and A02 and confirmed the menu
  does not alter server authorization or introduce external destinations.
