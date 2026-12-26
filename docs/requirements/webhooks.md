# Requirements: webhooks for releases (WHK)

* Status: Approved
* Approver: uid09552, 2026-12-26
* Scenarios: [features/webhooks.feature](features/webhooks.feature) (REST), [features/webhooks-delivery.feature](features/webhooks-delivery.feature) (delivery and change history), [features/webhooks-ui.feature](features/webhooks-ui.feature) (UI)
* Sources: [design](../designs/webhooks.md), [ADR 0028](../decisions/0028-outbound-webhooks.md), operations `listWebhooks`, `createWebhook`, `getWebhook`, `updateWebhook`, `deleteWebhook`, `listWebhookDeliveries`

| ID | Requirement |
| --- | --- |
| REQ-WHK-001 | A `user` in a session creates, changes and deletes webhooks of a project, at most 5 (409 beyond that, on a name used twice, and in an archived project). A `viewer` and an API key get 403; another tenant gets 404. |
| REQ-WHK-002 | The signing secret is shown once, on creation. The address is never returned; answers show its host. |
| REQ-WHK-003 | An address that is not `https`, has user info, a fragment or an IP address, or whose host is not allowed gets 422. Without allowed hosts, creating a webhook gets 409 `webhooks-disabled`. |
| REQ-WHK-004 | Recording a release, a rollback or a correction of one stores one delivery for each active webhook of the project that wants the type, in the same transaction. A refused or repeated call stores none. Beyond 1000 waiting ones a delivery is stored as failed. |
| REQ-WHK-005 | A delivery is a signed POST as described. A 2xx answer within 10 seconds makes it `succeeded`. |
| REQ-WHK-006 | A failed attempt is repeated with growing pauses, 10 attempts at most; then the delivery is `failed`. After 3 failed deliveries in a row the webhook switches itself off. Waiting deliveries of a webhook that is off are not sent. A hanging receiver holds up neither SBOM processing nor other tenants. |
| REQ-WHK-007 | The worker never connects to a refused address, whatever the name resolves to, and follows no redirect. |
| REQ-WHK-008 | The deliveries of the last 30 days are listed newest first; older ones are deleted. Each shows type, state, attempts, last status code and reason. |
| REQ-WHK-009 | Permanent deletion of a project removes its webhooks and deliveries. |
| REQ-WHK-010 | The project settings list the webhooks and their last deliveries. A `user` can add, change, switch off and delete them; a `viewer` sees them without actions. |
| REQ-WHK-011 | A change of a webhook is in the change history with its host and never with its address. |

The request format, the retry pauses, the refused address ranges and the secrets are described in the [design](../designs/webhooks.md), which is part of these requirements.
