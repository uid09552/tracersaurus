# Requirements: out of scope (SCOPE)

* Status: Proposed
* Approver: — (record name and date here on approval)
* Task: T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7))
* Scenarios: [features/scope.feature](features/scope.feature)
* Sources: README "What it is not", AGENTS.md hard rule 12, [ADR 0001](../decisions/0001-domain-model.md) (vulnerability data)

Negative requirements. They stop later work from drifting into another product.

| ID | Requirement |
| --- | --- |
| REQ-SCOPE-001 | No vulnerability data is stored or returned: vulnerability and VEX sections of an SBOM are kept only inside the raw file and are never parsed, indexed or returned except by downloading that file. No operation matches packages against CVEs. |
| REQ-SCOPE-002 | No operation or tool creates or edits work items in an external tracker. |
| REQ-SCOPE-003 | No operation or tool deploys, promotes or rolls back software; stage events record what happened elsewhere. |
