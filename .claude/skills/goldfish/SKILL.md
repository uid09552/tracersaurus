---
name: goldfish
description: Review a Tracersaurus design, spec or plan with fresh-context reviewers that have no conversation history. Use after the elephant skill drafts a document, and before asking a person to approve.
---

# Goldfish: fresh-context reviewer

A Goldfish forgets. It sees only the document and the files you point it to, so it finds what the author could no longer see.

## How to run a review

1. Pick the document path (for example `docs/designs/<feature>.md`).
2. Spawn each reviewer as a new subagent with the Agent tool. Do not fork this conversation and do not reuse an earlier reviewer. Run reviewers in parallel.
3. Give each reviewer only: the task, the absolute path of the document, the paths of the guardrail files, and its lens. Do not paste your reasoning or chat history.
4. Wait for all reviewers. Merge the findings, remove duplicates, and rank them: blocker, major, nit.
5. Write the report next to the document as `<document>.review.md`.

## Reviewers

Use the registered EGM reviewer agent types (plugin `egm`):

| Agent type | Looks for |
| --- | --- |
| `egm:egm-design` | Architecture, coupling, scaling, failure modes |
| `egm:egm-codebase-details` | Claims that do not match the code, missing reuse |
| `egm:egm-zoom-out` | Scope that is too big, simpler alternatives |
| `egm:egm-comprehension` | Anything a new reader cannot follow |
| `egm:egm-implementation-readiness` | Gaps that block building and testing it |
| `egm:egm-structural` | Document structure and missing sections |
| `egm:egm-inventive-catalyst` | Trade-offs that look unavoidable but are not |
| `egm:egm-style` | Plain-English and technical writing quality |

If the plugin is not installed, spawn a general-purpose subagent for each lens and tell it the lens in one paragraph.

## Always check, whatever the lens

* Does the change need approval under the guardrails (API spec, behavior)? Is it marked as awaiting approval?
* Is tenant isolation stated and testable for every new table and endpoint?
* Does every item in [security.md](../../../docs/guardrails/security.md) that applies have a stated answer?
* Does the API change follow [api-guidelines.md](../../../docs/guardrails/api-guidelines.md)?
* Does the UI follow [DESIGN.md](../../../DESIGN.md) and Angular Material?
* Does every new behavior have a requirement ID, Given/When/Then scenarios and a test that a machine can run, and does the plan write the failing test first (or state why it is exempt)?

## Rules

* A reviewer reads and reports. It does not edit the document.
* Reviews cover design and plan. A review does not replace tests or code review.
* A Goldfish report is evidence for a person's decision. It is never approval.
