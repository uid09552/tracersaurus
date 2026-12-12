# ADR 0014: Test-first practice and BDD tooling

* Status: Proposed
* Date: 2026-12-12
* Approver: —
* Task: T0.7 (m), [#12](https://github.com/uid09552/tracersaurus/issues/12)

## Context

Guardrail G10 requires test-first work: unit tests before code, and user-visible behavior as Given/When/Then scenarios in `docs/requirements/features/` that a person approves (T0.4). The scenarios must run against the real application and a disposable database (T0.11), and UI scenarios in a browser.

## Options

**Backend scenarios**
* **A1. `cucumber` crate** 0.23 (MIT OR Apache-2.0, maintained, async with tokio). Runs the `.feature` files directly, so the approved text is the test.
* **A2. Plain Rust integration tests** that mirror the scenarios by name. No new dependency, but the `.feature` text and the test can drift.

**UI scenarios**
* **B1. Playwright** (`@playwright/test`, Apache-2.0) with the same `.feature` files through `playwright-bdd`, or with tests named after the scenario IDs.
* **B2. Cypress.** Similar, weaker multi-browser support, less fit with the preinstalled Playwright in CI.

**Database for tests**
* **C1. A disposable Postgres per test run** (Docker or a local cluster), migrated from scratch, one schema or database per test worker.
* **C2. Mocks of the repository ports.** Fast, but do not test row-level security.

## Recommendation

**A1, B1 (with tests tagged by scenario ID; `playwright-bdd` only if the team wants generated steps), C1.**

* Every scenario carries one or more `@REQ-<AREA>-NNN` tags. Scenarios tagged `@ui` run in Playwright, the rest in `cucumber`.
* A traceability check (T0.11) fails the build if a requirement ID has no scenario, a scenario has no known ID, or a scenario is tagged `@wip` or `@ignore` on `main`.
* Unit tests with the built-in harness; table-driven tests read the glossary's case tables directly.
* The completion report records the red run before the code and the green run after.
* `cucumber` and `@playwright/test` are added with the G9 justification in T0.11.

## Decision

Pending approval.

## Consequences

* **Quality.** The approved scenario text is executable, so changing behavior means changing an approved file (G2).
* **CI.** Needs Docker or a Postgres service for C1; the verify workflow gains a Postgres service container in T0.11.
* **Rollout.** T0.11.
