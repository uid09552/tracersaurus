# Goldfish review: Compose Auth0 draft

Reviewers examined the initial draft before the operator asked to replace
Keycloak in the main Compose stack. The revised scope has not been reviewed
and needs a fresh review before approval.

## Blockers

1. Authenticated TLS, secret delivery, database-role provisioning and the
   proxy trust boundary need concrete designs and tests. The draft identifies
   these as unresolved; it does not authorize implementation.
2. The deployment and secret/trust-boundary changes need the appropriate ADR
   and human approval. The draft and proposed scenarios are not approvals.

## Major

1. The first draft lacked requirement IDs and scenarios. Added proposed
   deployment requirements and scenarios, and referenced existing
   authentication requirements. They remain subject to review and approval.
2. The example's names did not match existing runtime settings, and file-based
   secret inputs are unsupported. Added the intended mappings and marked the
   example explicitly unimplemented.
3. Callback and logout addresses, tenant provisioning, JWT claim types and
   failure tests needed clarification. Added these to the draft; further
   implementation details remain open.
4. The example was incomplete. It is now explicitly illustrative; all actual
   inputs must be enumerated after the unresolved design decisions.

## Resolutions and remaining work

The security and implementation blockers cannot be resolved by this review.
Do not treat the example as a working Auth0 configuration. A fresh review
must cover replacement of Keycloak, unchanged dev-mode behavior and the
resolved trust and secret interfaces.

No separate, production-ready deployment is proposed: the operator selected
no backup or recovery and a disposable non-production scope.
