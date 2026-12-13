# CI and approval gates

How pull requests are checked, and what a repository owner switches on in GitHub so the checks are binding. Task T0.8 ([#14](https://github.com/uid09552/tracersaurus/issues/14)).

## Workflows

| Workflow | Runs on | What it checks |
| --- | --- | --- |
| [verify.yml](../../.github/workflows/verify.yml) | every pull request and `main` | `make check-tools && make verify`: CI script tests, backend fmt, clippy, tests and `cargo deny`, frontend format, tests, production build and `npm audit` |
| [protected-paths.yml](../../.github/workflows/protected-paths.yml) | pull request opened, updated, labeled or unlabeled | Approval labels on guarded paths (below) |
| [backend-image.yml](../../.github/workflows/backend-image.yml), [frontend-image.yml](../../.github/workflows/frontend-image.yml) | `main`, and pull requests that touch the image | Build, test and scan the container images |

Every action is pinned to a full commit SHA with the release tag in a comment, and every workflow sets `permissions: contents: read`. To update an action, look up the tag's commit (`git ls-remote --tags https://github.com/<owner>/<action>.git`) and change SHA and comment together.

## Approval labels

A person adds the label **after** approving the change. The label records the approval; it does not grant it.

| Label | Required when the PR changes | Guardrail |
| --- | --- | --- |
| `api-change-approved` | `api/**` | G1 |
| `behavior-change-approved` | `docs/requirements/**`, `tests/golden/**` | G2 |

The rule lives in [.github/scripts/approval-gate.sh](../../.github/scripts/approval-gate.sh) and is tested by [approval-gate.test.sh](../../.github/scripts/approval-gate.test.sh), which `make verify` runs. The tests include "a PR that edits `api/` without the label fails" and "a PR with the label passes".

`CODEOWNERS` ([.github/CODEOWNERS](../../.github/CODEOWNERS)) asks the owner for review on every protected path: the two above plus `docs/guardrails/`, `docs/decisions/`, `backend/migrations/`, the manifests, `AGENTS.md` and `CLAUDE.md`.

## Traceability gate

Guardrail G10 makes the approved scenarios the specification, so the scenarios and the requirement list may not drift apart. [.github/scripts/traceability-check.sh](../../.github/scripts/traceability-check.sh) fails the build when a requirement ID has no scenario, a scenario carries no known requirement ID, a tag names no requirement, or a scenario is marked `@wip`, `@ignore` or `@skip`. Its tests are [traceability-check.test.sh](../../.github/scripts/traceability-check.test.sh); `make verify` runs both. New behavior therefore starts with a scenario in [docs/requirements/features/](../requirements/features/) (protected path, G2).

## Branch protection (repository settings)

The checks bind only once `main` is protected. Branch protection and rulesets on a private repository need GitHub Pro, Team or Enterprise (or a public repository). Until then the checks report but do not block. Settings, Rules, Rulesets, New branch ruleset, target `main`:

1. **Require a pull request before merging**, with 1 approval, **Require review from Code Owners**, and dismiss stale approvals on new commits.
2. **Require status checks to pass**: `make verify` (job `verify`) and `approval-labels`. Require branches to be up to date.
3. **Block force pushes** and **Restrict deletions**.
4. Do not add bypass actors, so agents and automation follow the same path as people.

Also check Settings, Actions, General: Actions enabled, and workflow permissions "Read repository contents".
