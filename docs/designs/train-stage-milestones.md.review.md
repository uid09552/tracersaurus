# Goldfish review: train stage milestones

Eight fresh-context general-purpose reviewers covered architecture, codebase
alignment, scope, comprehension, implementation readiness, structure,
alternatives and style.

## Blocker

* **Human approval was outstanding at review.** The person subsequently
  approved the proposed requirements and scenarios in the session, including
  changes to existing REQ-DSH-037 and REQ-DSH-040.

## Major findings and disposition

* **Partial reads and failure precedence were ambiguous.** Added independent
  states for project stages, timeline and each train's milestones. Member
  bars remain explicitly labeled during milestone failure; the affected source
  is marked unavailable and retry and trace IDs are shown.
* **Overlapping bars and accessible labels were underspecified.** Added a
  deterministic lane rule, expanding row height, source and complete date
  labels, and a train-stage text table. The existing member date table is not
  an alternative for this panel.
* **Stale responses and project isolation were underspecified.** Added
  project/train cache keys, cancellation and generation checks, separate
  range checks for timeline data, and project-switch tests.
* **Timeline truncation lacked a UX.** Added an omission notice and a prompt
  to narrow the range, without treating omitted data as empty.
* **The sources and completeness of milestone data were unclear.** The design
  now distinguishes timeline bubbles from full train milestone lists, specifies
  the active stage endpoint and existing API wrapper changes, and avoids
  refetching complete milestone lists solely for range changes.
* **Unbounded milestone responses are a resource risk.** Documented the
  unpaginated endpoint and single-pass processing. Rejected a client-side
  item cap: it cannot bound the already downloaded response and would make
  earliest/latest dates unreliable. A server limit or pagination requires a
  separately approved API change.

## Nits

Clarified Unicode normalization and rename behavior, full dates on clipped
bars, the existing done convention, and tests for edge cases and cross-tenant
coverage. Existing unrelated styling and the timeline custom-range limit are
outside this change.

The review is not approval; the approval above came separately from a person.
