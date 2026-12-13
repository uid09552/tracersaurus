# ADR 0016: UI library, Siemens iX instead of Angular Material

* Status: Proposed
* Date: 2026-12-13
* Approver: —
* Task: UI cockpit shell

## Context

`AGENTS.md` rule 4 and `DESIGN.md` allow only Angular Material. The product owner asked for the cockpit (side menu on the left, profile menu on the right) to use the **Siemens iX** design system (<https://ix.siemens.io/docs/components/overview>) and to record that in `DESIGN.md`. Replacing the UI library is an architecture change (rule 7), so it needs this ADR and an approval. The product owner stated that approval is given in the pull request. **This ADR was written in the same pull request as the first iX code; the approval in that pull request is what makes it binding. Until then the status stays Proposed.**

## Options

**A. Keep Angular Material.** No change. Does not meet the request.

**B. Siemens iX for everything, remove Angular Material (recommended, implemented in the pull request).**
* `@siemens/ix`, `@siemens/ix-angular` (standalone components), `@siemens/ix-icons`. All MIT, version 6.1.0 at the time of writing; peers `luxon`, `@stencil/core`, `@floating-ui/dom`.
* Application shell, menu, header, avatar and dropdown, tables, forms, dialogs and themes come from one system. One look, light and dark through `data-ix-color-schema`.
* Web components built with Stencil, loaded lazily per component. The first bundle is about 0.96 MB raw (0.18 MB transferred), against 0.5 MB before; the budget error limit of 1 MB is unchanged and now close.
* Angular Material and the CDK are removed, so there is one UI library, not two.
* No fonts or icons are fetched from another origin: iX falls back to system fonts, icons are bundled one by one.

**C. iX for the shell only, Material for the rest.** Two design languages on one screen and two libraries to patch. Rejected.

## Decision

Proposed: **B**.

## Consequences

* **Security:** a new third-party package tree in the frontend (`npm audit` shows no findings). The CSP stays `default-src 'self'` with `style-src 'unsafe-inline'` as before; no new origin. Check `npm audit` and the license allow-list on every update.
* **Operations:** bundle size is close to the error limit; later features that import more of iX through `@siemens/ix-angular` (not `/standalone`) will break the build. Use the standalone entry and `provideIx()`.
* **Migration:** the tasks that name `mat-table`, `mat-dialog` and other Material components (T2.3, T3.4, T4.6, T4.7, T5.3, T6.5, T7.6) use the iX equivalents named in `DESIGN.md`. Their issue texts should be updated by a person.
* **Out of scope here:** graph and calendar libraries stay open questions as before.
