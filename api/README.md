# API contract

This folder holds the approved HTTP API contract for Tracersaurus.

* `openapi.yaml` (OpenAPI 3.1) will be the single source of truth. It does not exist yet. It is written after the glossary and data model are agreed.
* Changes to anything in this folder need human approval (guardrail G1). Propose the diff and wait.
* Rules for the contract are in [docs/guardrails/api-guidelines.md](../docs/guardrails/api-guidelines.md).
* CI will check that the spec generated from the Rust code equals this file, that it passes Spectral lint, and that it has no breaking changes against the base branch.
* The Angular client is generated from this file.
