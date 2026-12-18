# Goldfish review: project row navigation

Eight fresh-context reviews covered design, codebase details, scope,
comprehension, implementation readiness, structure, alternatives and writing.

## Blocker

* **Behavior approval:** The new requirement and scenarios needed a person's
  approval and inclusion in the canonical project requirements and feature
  file. uid09552 approved them on 2026-12-18; they are now recorded there.

## Major findings and resolutions

* **Navigation and action isolation:** Specify the exact dashboard URL, avoid
  merging list filters, and exclude the Actions cell from row double-click.
  Added to the design and test plan.
* **Accessibility:** Define per-project button names, focus-visible and
  keyboard-triggered tooltips; retain Open as the keyboard alternative to
  double-click. Added.
* **Overflow and scope:** The project table needs a labelled, keyboard-usable
  horizontal scroll region, not an unintended new vertical scroll limit.
  Desktop and compact viewport checks and the separate styling scope are now
  explicit.
* **Tenant isolation:** Existing server checks remain authoritative. The
  verification plan now checks existing cross-tenant dashboard coverage and
  calls for a negative test if the changed flow leaves a gap.
* **Form and details layout:** Archived is edit-only. The user chose a compact
  overview that keeps sections visible and permits vertical scrolling.

The suggestion to replace double-click with a project-name link was not adopted:
the user explicitly requested double-click, and a keyboard-accessible Open
action remains. Review is not approval.
