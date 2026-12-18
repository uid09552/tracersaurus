# UI design system

This file defines how the Tracersaurus UI looks and behaves. It is about the user interface. Architecture and feature designs go in `docs/designs/`. `AGENTS.md` and `CLAUDE.md` link here. Changing the look of an existing screen is a behavior change that needs approval. Following this file in a new screen does not.

## Foundations

* **Framework:** Angular with standalone components and signals.
* **Components:** Siemens iX ([ix.siemens.io](https://ix.siemens.io/docs/components/overview)): `@siemens/ix`, `@siemens/ix-angular` and `@siemens/ix-icons`. It replaces Angular Material ([ADR 0016](docs/decisions/0016-ui-library-siemens-ix.md)). Do not add another UI library. The two exceptions to approve case by case are a calendar library and a graph rendering library (both behind a thin wrapper component).
* **Imports:** import components from `@siemens/ix-angular/standalone` only. Never import `IxModule` or `@siemens/ix-angular` itself: it pulls every component into the first bundle. Components and icons are registered once in `src/app/shell/ix.ts` (`provideIx()`); register each new icon there with `addIcons`. Exception, to keep the first bundle under its size budget: pieces of the shell that load on demand (`shell/project-switcher.ts`, `shell/dev-banner.ts`, `pages/projects/projects.ts`) use the iX web components directly (`CUSTOM_ELEMENTS_SCHEMA`) instead of their Angular wrappers, which add about 120 kB. Do the same for another component only when the budget forces it.
* **Theme:** the iX `community` theme in the light scheme, set once on `<html>` (`data-ix-theme="community" data-ix-color-schema="light"`; switched from `system` on the owner's request for the main dashboard, whose design is light). The dark rules stay for a later switch. Use iX tokens (CSS variables such as `--theme-color-*`, `--theme-font-family`) and iX text classes (`ix-text-h1`, ...). No hard-coded hex colors, font sizes or pixel radii in component styles.
* **Density and spacing:** iX default density. Use the iX spacing tokens.
* **Icons:** `ix-icon` with the iX icon set (`@siemens/ix-icons`), bundled one icon at a time. No icon fonts, no runtime fetch.
* **No external requests:** the built page loads no font, script or icon from another origin (checked by `frontend/tests/self-hosted-assets.test.mjs`).

## Layout

* **App shell (the cockpit):** `ix-application` with
  * a header (`ix-application-header`) that shows the product name, and on its **right** the **profile menu**: an `ix-avatar` whose dropdown has **User Profile**, **Settings** and **Logout** (`ix-dropdown-item`). Tenant name and project switcher go next to the title when they exist;
  * a **side menu on the left** (`ix-menu`): Dashboard; an expandable Workspace category (Projects, Services); an expandable Release Management category (Releases, Calendar); and Search. The active item is marked active. The menu collapses to icons and expands on demand;
  * the page area (`ix-content`) with the router outlet.
* Pages: Dashboard, Projects, Project overview, Releases, Release detail, Calendar, Dependency graph, Services, User Profile, Settings, Signed out. Settings has two parts: project settings (stages, stage rules) and personal settings (API keys). User Profile shows name, tenant and role (read-only).
* Every page starts with one `h1` (iX class `ix-text-h1`) that names it. A page that is not built yet says so.
* Logout ends the session and leads to the Signed-out page. Until OIDC login exists it only navigates there.
* iX adapts to narrow screens: the menu becomes a drawer, header items move into a dropdown. Every screen works on a compact width.

## Component choices

| Need | Use |
| --- | --- |
| Lists of releases, services, SBOM packages | `ix-table`-style lists: `ix-list`, or a table with iX classes and `ix-pagination` (cursor paging wrapped), sticky header |
| Filters | `ix-filter-chip`, `ix-select`, `ix-input` |
| Stage progress of one release | `ix-workflow-steps` (read-only) with planned and actual dates |
| Calendar of planned and actual releases | A calendar library wrapped in one component, themed with the tokens |
| Dependency graph | A graph library wrapped in one component, with a table view of the same data as an alternative |
| Release notes | Sanitized markdown rendered inside `ix-card` |
| Forms | Reactive forms with `ix-input`, `ix-select`, `ix-textarea` and their helper and error text |
| Confirmations | `ix-modal` (through `ModalService`) for destructive or amending actions |
| Feedback | `ix-toast` for results, inline field errors on the input |
| Upload | `ix-upload` drop zone with progress and a result summary |
| Empty states | `ix-empty-state` |

## Behavior rules

* **Roles:** a `viewer` sees no create, edit or delete controls. Controls are hidden, not just disabled, except where a disabled control with a tooltip explains why. The server still enforces the role.
* **Dev mode:** when `/me` reports `devMode`, a permanent, non-dismissible banner says "Dev mode: authorization is disabled" on every page.
* **API keys (personal settings):** a table of my keys (name, prefix, role, expiry, last used), a create dialog (name, role limited to my role, expiry), and a one-time secret view with a copy button and a warning that it cannot be shown again. Revoking asks for confirmation.
* Every screen has loading, empty, error and partial-data states. The error state shows the `traceId` from the API problem response.
* Dates: show planned and actual separately, as DD-MM-YYYY (`src/app/shared/dates.ts`), with the time zone on hover. Never show a date without saying which stage it belongs to.
* Truncated graph or list responses say so ("Showing 5,000 of more nodes") and offer a narrower view.
* Amending release history asks for a reason and shows that the old value stays in the history.
* The UI never shows data from another tenant and never sends a tenant ID. The API decides.
* No state is only in the URL-less UI: filters, selected project and selected release are in the URL, so links can be shared.

## Accessibility

* WCAG 2.2 AA. Keyboard reachable, visible focus, labels on every control, 4.5:1 text contrast (the iX tokens give this when used unchanged).
* The graph and the calendar each have a text or table alternative.
* An automated axe check runs on every page in the Playwright tests.

## Testing the UI

* Tests assert on API data and on page structure with stable `data-testid` attributes (counts of rows, nodes and edges; an event on a given date). They do not compare screenshots.
* The Angular API client is generated from the OpenAPI file. Do not hand-write API types.

## Content

* Plain, direct labels. Use the glossary terms: Service, Service version, Release, Stage. Do not use "component" for a first-party service.
