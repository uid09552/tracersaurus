# Review: MCP delete milestone

Eight fresh-context reviewers covered design, codebase details, scope,
comprehension, implementation readiness, structure, alternatives and writing.
Review is evidence, not approval.

## Blocker before implementation

Human approval is required for the exact MCP contract, REQ-MCP-006 change,
REQ-MCP-007 and scenarios, and the narrowly scoped ADR 0009 amendment. The
proposal remains a draft.

## Resolved in the draft

* Specify the feature file and requirement tags, anonymous and unknown-role
  denial, audit/redaction and storage-failure tests.
* Specify the 204 MCP result, viewer error, repeated-delete behavior and
  archived-train lookup ordering; explicitly cover encoded names.
* Record that deleting a reached milestone deletes its value, and that audit
  log retention is an operational matter, not an assurance of data recovery.
* Identify the existing no-delete invariant test and dependent design and
  guide that need updating.
* Clarify that the annotation is advisory, the MCP contract omits the REST
  base path, and the existing milestone name is unique within its train.

## Findings not adopted

* Replace the existing name-based REST endpoint with an opaque milestone ID:
  outside this narrow adapter change and inconsistent with the existing
  contract. The proposed tool preserves the established natural key.
* Change the adapter to call a use case directly: ADR 0009 explicitly accepts
  in-process REST dispatch with the caller's context; this change adds no new
  architecture.
* Remove the generic stored-text warning from the tool description: the
  existing generator appends it to every tool. A special-case generator change
  would expand scope without improving deletion behavior.
* Impose a new validation rule for deletion: the tool must retain existing
  REST behavior; boundary cases should be tested instead.

The encoded-name and failure-path tests may expose existing behavior requiring
a separately scoped fix. They must pass before implementation is considered
complete.
