# Project row navigation and editing

* **Status:** Approved by uid09552, 2026-12-18.
* **Scope:** Project list and its existing create/edit dialog.
* **Related:** [project requirements](../requirements/projects.md),
  [UI design](../../DESIGN.md), [security](../guardrails/security.md).

## Problem and goals

The project list's Open action changes `?project=` on the list rather than
opening the dashboard. The user wants project rows to open on double-click,
compact icon actions, and a less cramped edit form.

Open and double-click will lead to the selected project's existing dashboard.
The Stages and services action continues to open its existing page, and Edit
continues to open the existing dialog. The form retains its existing fields,
validation and save behavior; only its layout changes.

Row navigation and compact row actions apply to project rows only. Other table
actions, APIs, Service versions, Releases, Stages and SBOM components are
unchanged.

The user also requested that pages fit the available width without page-level
horizontal scrolling. Vertical page scrolling remains available. Wide tables
scroll within their own containers instead of widening the page. Check this on
the project list and service-version details at desktop and compact widths;
do not clip content or disable vertical scrolling. This is a styling change,
not a change to which data or sections are displayed.

## Proposed requirement: REQ-PROJ-008

On the project list, Open and a double-click on a project's non-interactive
row area open the dashboard for that project. Row actions remain independently
operable and do not trigger row navigation. Open, Stages and services, and Edit
are compact icon buttons with accessible names and tooltips; Edit is hidden
from a `viewer`. A keyboard user can open the same dashboard using Open.

The dashboard URL is `/?project=<project-id>`, opened in the current tab with
normal browser history. Project-list filters and
selection of a different project's release train or stages are not copied to
that URL. The dashboard's existing project selection and error handling apply.

```gherkin
@REQ-PROJ-008 @ui
Scenario: Open a project dashboard
  Given the project list shows the project "shop"
  When I activate the Open action for "shop"
  Then the dashboard opens with "shop" selected

@REQ-PROJ-008 @ui
Scenario: Open a project by double-clicking its row
  Given the project list shows the project "shop"
  When I double-click a non-interactive area of the "shop" row
  Then the dashboard opens with "shop" selected

@REQ-PROJ-008 @ui
Scenario: Row actions stay independent
  Given I am a user and the project list shows "shop"
  When I activate Edit for "shop"
  Then the edit project dialog opens without navigating to the dashboard

@REQ-PROJ-008 @ui
Scenario: Keyboard and viewer access
  Given I am a viewer and the project list shows "shop"
  When I focus and activate Open for "shop" using the keyboard
  Then the dashboard opens with "shop" selected
  And no Edit action is offered
```

The row's Name, Labels and Created cells are non-interactive row areas. The
Actions cell is excluded from row navigation, including clicks on nested icons
or text. Double-clicking an action must not initiate a second row navigation.
The row double-click is a convenience, not the only way to open a project.

The icon buttons have accessible names and tooltips: “Open [project] dashboard”,
“Stages and services for [project]” and “Edit [project]”. Tooltips appear on
pointer hover and keyboard focus; keyboard focus is visible. Use registered iX
icons, and preserve the existing Stages and services URL `/projects/<id>`.

## UI

Use Siemens iX icon buttons and registered iX icons, with accessible labels.
Keep controls keyboard reachable and preserve existing role checks. Use iX
spacing tokens to stack the project dialog's Name, Description and Labels
fields with space between them, allow the inputs to use the available width,
and place Archived below the fields in edit mode only. Keep the existing modal controls,
messages and save flow. Check desktop and compact widths, including long labels.
Wrap a wide project table in a labelled, keyboard-focusable horizontal scroll
region, without adding a vertical scroll limit to that table.

Service and service-version details get a denser, professional overview with
smaller section headings and spacing. Existing sections and data remain visible;
vertical page scrolling remains available for content that does not fit.
Do not introduce tabs that hide sections, truncate data, or change actions.

## Data, API and security

No schema, tables, API changes or new dependencies. OpenAPI diff: none.
Navigation uses the project ID from the existing tenant-scoped list, not a
tenant identifier. The server remains responsible for authorization and tenant
isolation; a viewer can navigate but cannot edit. No new origin or external
resource is introduced.

OWASP: A01 applies (existing server-side access checks stay authoritative);
A02 applies (no configuration or dev-mode changes). A03-A10 introduce no
new dependencies, cryptography, inputs, trust boundaries, authentication,
stored data, logs or error-handling changes.

## Alternatives

Opening Stages and services was rejected: the user selected the dashboard.
Single-click row navigation was rejected to preserve ordinary text selection.
Changing every table is deferred until their detail destinations are specified.

## Verification and tasks after approval

1. Add failing Playwright tests for both Open and double-click with an exact
   dashboard URL containing only the selected project, row-action isolation
   including double-clicks on Edit and Stages and services, keyboard access,
   accessible names, viewer restrictions, and existing edit/create behavior.
   Confirm existing cross-tenant denial tests cover dashboard data; add a
   negative regression test if the changed flow introduces a coverage gap.
2. Implement the navigation and compact controls using existing components.
3. Adjust the modal, details overview and page-width layout without changing
   behavior. Styling is exempt from test-first. Inspect the dialog and details,
   and verify at 1280x720 and 390x844 that the page has no horizontal overflow,
   wide tables remain keyboard-scrollable and no content is clipped.
4. Run the focused project Playwright suite including axe, frontend formatting
   and lint, production build, and `make verify`. No golden dataset applies.
