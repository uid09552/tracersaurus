# UI design system

This file defines how the Tracersaurus UI looks and behaves. It is about the user interface. Architecture and feature designs go in `docs/designs/`. `AGENTS.md` and `CLAUDE.md` link here. Changing the look of an existing screen is a behavior change that needs approval. Following this file in a new screen does not.

## Foundations

* **Framework:** Angular with standalone components and signals.
* **Components:** Angular Material and the Angular CDK only. Do not add another UI library. The two exceptions to approve case by case are a calendar library and a graph rendering library (both behind a thin wrapper component).
* **Design language:** Material Design 3. Use the Angular Material M3 theme.
* **Theme:** defined once with the Material theming API (`mat.theme`). Use system tokens (`--mat-sys-*`) for color, typography and shape. No hard-coded hex colors, font sizes or pixel radii in component styles. Provide a light and a dark theme from day one.
* **Density and spacing:** default Material density. Use a 4px spacing scale.
* **Icons:** Material Symbols through `mat-icon`.

## Layout

* App shell: top app bar with tenant name, project switcher and user menu. A navigation rail on desktop and a drawer on narrow screens.
* Pages: Projects, Project overview, Releases, Release detail, Calendar, Dependency graph, Services, Settings. Settings has two parts: project settings (stages, stage rules) and personal settings (profile, API keys).
* Breakpoints follow Material window size classes: compact, medium, expanded. Every screen works on compact width.

## Component choices

| Need | Use |
| --- | --- |
| Lists of releases, services, SBOM packages | `mat-table` with `mat-sort`, `mat-paginator` (cursor paging wrapped), sticky header |
| Filters | `mat-chip-listbox`, `mat-select`, `mat-form-field` (outline) |
| Stage progress of one release | `mat-stepper` (read-only) or a chip row, with planned and actual dates |
| Calendar of planned and actual releases | A calendar library wrapped in one component, themed with the tokens |
| Dependency graph | A graph library wrapped in one component, with a table view of the same data as an alternative |
| Release notes | Sanitized markdown rendered inside `mat-card` |
| Forms | Reactive forms, `mat-form-field`, inline validation messages |
| Confirmations | `mat-dialog` for destructive or amending actions |
| Feedback | `mat-snack-bar` for results, inline `mat-error` for field errors |
| Upload | Drop zone with progress and a result summary |

## Behavior rules

* **Roles:** a `viewer` sees no create, edit or delete controls. Controls are hidden, not just disabled, except where a disabled control with a tooltip explains why. The server still enforces the role.
* **Dev mode:** when `/me` reports `devMode`, a permanent, non-dismissible banner says "Dev mode: authorization is disabled" on every page.
* **API keys (personal settings):** a table of my keys (name, prefix, role, expiry, last used), a create dialog (name, role limited to my role, expiry), and a one-time secret view with a copy button and a warning that it cannot be shown again. Revoking asks for confirmation.
* Every screen has loading, empty, error and partial-data states. The error state shows the `traceId` from the API problem response.
* Dates: show planned and actual separately, in the user's locale, with the time zone on hover. Never show a date without saying which stage it belongs to.
* Truncated graph or list responses say so ("Showing 5,000 of more nodes") and offer a narrower view.
* Amending release history asks for a reason and shows that the old value stays in the history.
* The UI never shows data from another tenant and never sends a tenant ID. The API decides.
* No state is only in the URL-less UI: filters, selected project and selected release are in the URL, so links can be shared.

## Accessibility

* WCAG 2.2 AA. Keyboard reachable, visible focus, labels on every control, 4.5:1 text contrast (the M3 tokens give this when used unchanged).
* The graph and the calendar each have a text or table alternative.
* An automated axe check runs on every page in the Playwright tests.

## Testing the UI

* Tests assert on API data and on page structure with stable `data-testid` attributes (counts of rows, nodes and edges; an event on a given date). They do not compare screenshots.
* The Angular API client is generated from the OpenAPI file. Do not hand-write API types.

## Content

* Plain, direct labels. Use the glossary terms: Service, Service version, Release, Stage. Do not use "component" for a first-party service.
