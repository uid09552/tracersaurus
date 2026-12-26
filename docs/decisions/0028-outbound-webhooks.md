# ADR 0028: Outbound webhooks

* Status: Accepted
* Date: 2026-12-26
* Approver: uid09552, 2026-12-26

## Context

Other systems want to be told about releases. The only outbound call today is to the identity provider, whose address the operator sets. Webhooks call addresses that users enter. Design: [webhooks.md](../designs/webhooks.md).

## Options

* **A. Webhooks sent by the worker, to hosts the operator allows.** Reuses the job queue (ADR 0006) and TLS (ADR 0017). The operator has to act before a new host works.
* **B. As A, but any public host.** Easier for users. Every user of a tenant can make the server call any address on the internet, and the address filter is the only defense against reaching internal systems.
* **C. No outbound calls: a feed that others poll** (`GET /stage-events?since=…`). No new trust boundary. Every consumer needs a poller and an API key, and is told late.
* **D. A message broker.** A second system to run; rejected in ADR 0006 for the same reason.

## Decision

Option A. Signing secrets are derived from an operator key instead of stored; the alternative, storing them encrypted, needs the same key and an encryption scheme on top.

## Consequences

* The worker needs egress to the allowed hosts. Release data leaves the system, to hosts the operator allowed and a `user` chose.
* Three new settings (`webhook_allowed_hosts`, `webhook_private_hosts`, `webhook_signing_key`) must match between service and worker.
* Addresses are stored in clear text; encrypting them would need key handling that nothing else in the product has, so the risk is accepted with this ADR: someone who can read the database could post to those addresses.
* In `security.md`, the outbound rule in A01 is extended from work-item calls to webhooks.
* Two direct dependencies of `apps/service`, `hmac` and `sha2`, for the signature; both are in the build already.
* Rollout: migration first, then service and worker. An old worker ignores the new job kind.
