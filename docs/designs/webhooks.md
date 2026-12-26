# Design: webhooks for releases

Status: **approved by the user on 2026-12-26** ("yes, implement all three plans as designed"), being implemented. It adds operations, two tables, two direct dependencies and a new trust boundary (outbound calls to addresses users enter), so it also needs an ADR; the text proposed for ADR 0028 is at the end. It needs [roll-back-release.md](roll-back-release.md) first, for the `rolledBack` event.

## Problem

Other systems (chat relays, ticket systems, dashboards) must poll to learn that a version was released. A webhook tells them: when a release is recorded, Tracersaurus sends an HTTPS POST to a configured address.

## Behavior

A project has up to 5 webhooks. Each has a name, an HTTPS address, the event types it wants, and an on/off switch.

| Type | Sent when |
| --- | --- |
| `release.recorded` | a `released` event is recorded |
| `release.rolledBack` | a `rolledBack` event is recorded |
| `release.corrected` | an event of any kind supersedes a `released` or `rolledBack` event (sent instead of the two above) |

1. The delivery is stored in the same transaction as the stage event, by both write paths (`recordStageEvent`, `registerRelease`). A refused or repeated call sends nothing.
2. The worker sends it. A 2xx answer within 10 seconds is success. Everything else, redirects included, is a failure and is tried again after 30 s, 1 min, 2 min and so on up to 1 h, 10 attempts in all (about 3 hours). Then the delivery is `failed` and stays visible.
3. Delivery is at least once and in no guaranteed order. The receiver uses `webhook-id` to drop repeats and `data.event.recordedAt`, which is strictly increasing for one service version, to order.
4. A webhook that is switched off, or whose address is changed, also affects waiting deliveries: at their next attempt they become `failed` with the reason `switchedOff`, or go to the new address. Deleting a webhook deletes its deliveries. An attempt already on its way is not called back.
5. After 3 deliveries in a row have used up all attempts, the webhook switches itself off (`active: false`, `pausedAt` set). Changing `active` to `true` starts it again.
6. **Load.** The worker sends 8 deliveries at a time, at most 2 of one tenant and 1 of one webhook, so a hanging receiver holds up only itself. A webhook has at most 1000 waiting deliveries; further ones are stored as `failed` with the reason `queueFull`.
7. Entering old releases sends webhooks too. `actualAt` tells the receiver that the release is old.
8. Deliveries are deleted after 30 days, and finished delivery jobs after 7.
9. Webhooks are off until the operator allows hosts (below). Creating one is then 409 with the problem type `https://tracersaurus.dev/problems/webhooks-disabled`.
10. An archived project accepts no new webhooks (409).

### Request

Headers follow the open [Standard Webhooks](https://www.standardwebhooks.com/) convention, so receivers can use an existing library: `webhook-id` (the delivery ID, the same on every attempt), `webhook-timestamp` (seconds, of this attempt) and `webhook-signature` (`v1,` and the base64 HMAC-SHA256 of `id.timestamp.body`).

```json
{
  "type": "release.recorded",
  "timestamp": "2027-01-16T09:30:02.114Z",
  "data": {
    "project": { "id": "…", "name": "shop" },
    "service": { "id": "…", "name": "orders" },
    "serviceVersion": { "id": "…", "version": "2.5.0" },
    "stage": { "id": "…", "name": "prod" },
    "event": { "id": "…", "kind": "released", "actualAt": "2027-01-16T09:30:00Z", "recordedAt": "2027-01-16T09:30:02.114Z", "source": "ci" }
  }
}
```

`event` also has `plannedDate`, `reason` and `supersedes` when they are set. `timestamp` is the time the event was recorded; the header carries the time of the attempt. The body never names the person who recorded the event. It is built when it is sent, so names are current.

The format is fixed. Slack and Teams expect their own; a small relay translates. Templates are not included.

## Addresses the server may call (SSRF)

Users choose the address and the server calls it from inside the network, so this is the main risk. All of these hold:

1. **Operator allowlist.** `webhook_allowed_hosts` lists hosts, for example `hooks.example.com`, `*.example.org` or `relay.internal:8443`. `*.` matches one or more labels in front. Empty (the default) means webhooks are off. This follows the rule in [security.md](../guardrails/security.md) for outbound calls.
2. **Shape.** `https` only, no user info, no fragment, no IP address as host, at most 2000 characters. The port is 443 unless the entry names another.
3. **Resolved addresses.** The worker resolves the name once, checks every address and connects to a checked one, so a changed DNS answer cannot redirect it. If one address is refused, there is no connection.
   * Always refused: `0.0.0.0/8`, `127.0.0.0/8`, `169.254.0.0/16`, `192.0.0.0/24`, `192.0.2.0/24`, `198.18.0.0/15`, `198.51.100.0/24`, `203.0.113.0/24`, `224.0.0.0/3`, and every IPv6 address outside `2000::/3` and `fc00::/7`, plus `2001::/23`, `2001:db8::/32`, `2002::/16` and the metadata address `fd00:ec2::254`. `64:ff9b::/96` lies outside the accepted ranges. IPv4 written as IPv6 (`::ffff:0:0/96`) is checked as IPv4.
   * Refused unless the host is also listed in `webhook_private_hosts` (exact names, no `*.`): `10.0.0.0/8`, `172.16.0.0/12`, `192.168.0.0/16`, `100.64.0.0/10`, `fc00::/7`. The permission is per host, so allowing an internal relay does not open private addresses to the others.
4. **No redirects**, no proxy variables, no credentials other than the signature.
5. **The answer is thrown away.** Only the status code is kept. The delivery list shows it and one of a few fixed reasons (see `lastError` in the API), never the body.
6. The checks run when the webhook is saved (1 and 2, 422 otherwise) and at every attempt (all), so a narrowed allowlist also stops existing webhooks, after the restart that loads it. A 422 says that the host is not allowed; it does not list the allowed ones, which are the operator's data.

Certificates are verified as in ADR 0017, with no switch to turn that off.

## Secrets

* **Signing secret.** Not stored. It is derived: `HMAC-SHA256(webhook_signing_key, "tracersaurus-webhook-v1" ‖ tenant ID ‖ webhook ID)`, shown once in the answer to `createWebhook` as `whsec_…`. `webhook_signing_key` is a new setting (at least 32 random bytes, base64), needed by the service and the worker, and never logged. A database leak does not reveal signing secrets. The cost: changing the key changes every webhook's secret at once, and a new secret for one webhook means creating it again. If hosts are allowed and the key is missing or too short, neither the service nor the worker starts.
* **Address.** Chat relays put a token in the path, so the address is treated as a secret: it can be written but is never returned, logged or put in the change history. Answers show `host` only. **It is stored in clear text**, protected by row-level security and database access only. Someone who can read the database could post to those addresses. The ADR names this risk for the approver.
* The job payload holds the delivery ID only (ADR 0006).

## Who may do what

* `viewer` and `user` read the list and the deliveries.
* Creating, changing and deleting need the role `user` **and a logged-in session**, as for API keys (REQ-KEY-006): a leaked pipeline key must not set up a lasting outflow of data.
* MCP gets the two read tools only, `list_webhooks` and `list_webhook_deliveries`. Reason for no write tools: MCP clients act on free text that can carry instructions, and an outbound address is exactly what such an instruction would ask for.
* Every change is in the audit log and the change history, without the address. A changed address shows as a new `urlChangedAt`, so it leaves a trace even when the host stays the same.

## Requirements (to be added on approval, new file `docs/requirements/webhooks.md`)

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
| REQ-WHK-011 | A change of a webhook is in the change history with its host and never with its address. |
| REQ-WHK-010 | The project settings list the webhooks and their last deliveries. A `user` can add, change, switch off and delete them; a `viewer` sees them without actions. |

```gherkin
Background:
  Given the operator allows the webhook host "hooks.example.com"
  And I am a "user" of tenant "acme" in a session

@REQ-WHK-001 @REQ-WHK-002
Scenario: Create a webhook
  When I create the webhook "relay" for "https://hooks.example.com/t/abc" in "shop"
  Then the response status is 201 with a secret starting with "whsec_"
  And listing the webhooks shows the host "hooks.example.com" and neither the address nor the secret

@REQ-WHK-001
Scenario Outline: Who cannot create a webhook
  Given I am <caller>
  When I create a webhook in "shop" of tenant "acme"
  Then the response status is <status>
  Examples:
    | caller                               | status |
    | a "viewer" of tenant "acme"          | 403    |
    | a pipeline with an API key of "acme" | 403    |
    | a "user" of tenant "globex"          | 404    |

@REQ-WHK-003
Scenario Outline: Refused addresses
  When I create a webhook for "<address>"
  Then the response status is 422 and names "/url"
  Examples:
    | address                            |
    | http://hooks.example.com/x         |
    | https://other.example.net/x        |
    | https://user@hooks.example.com/x   |
    | https://169.254.169.254/latest     |
    | https://hooks.example.com:8443/x   |

@REQ-WHK-004
Scenario: A release is delivered once
  Given an active webhook for "release.recorded" in "shop"
  When a pipeline registers "orders 2.5.0" for "prod" twice
  Then one delivery of type "release.recorded" is stored

@REQ-WHK-004
Scenario Outline: The type of a delivery
  Given an active webhook for all types in "shop"
  And "orders 2.5.0" was released to "prod"
  When I <action>
  Then one more delivery is stored, of type "<type>"
  Examples:
    | action                                            | type              |
    | roll it back                                       | release.rolledBack |
    | correct its release time                          | release.corrected |
    | supersede its release with a planned event        | release.corrected |

@REQ-WHK-005
Scenario: The receiver can check the signature
  Given a delivery is waiting
  When the worker sends it
  Then the signature matches the body, the time and the secret of the webhook
  And after the answer 204 the delivery is "succeeded"

@REQ-WHK-006
Scenario: A webhook that is switched off
  Given a delivery is waiting and its webhook is switched off
  When the worker takes it
  Then nothing is sent and the delivery is "failed" with the reason "switchedOff"

@REQ-WHK-006
Scenario: A webhook pauses itself
  Given two deliveries in a row have failed for good
  When a third one fails for good
  Then the webhook is not active

@REQ-WHK-006
Scenario: A hanging receiver does not block others
  Given the receiver of tenant "globex" does not answer and has 50 waiting deliveries
  When "acme" uploads an SBOM and records a release
  Then the SBOM is parsed and the delivery of "acme" is sent before those of "globex" are done

@REQ-WHK-006
Scenario: A receiver that is down
  Given the receiver answers 503
  When the worker has tried 10 times
  Then the delivery is "failed" with status code 503

@REQ-WHK-007
Scenario Outline: An allowed name that points inside
  Given "hooks.example.com" resolves to "<ip>"
  When the worker sends a delivery
  Then no connection is made and the reason is "address not allowed"
  Examples:
    | ip               |
    | 127.0.0.1        |
    | 169.254.169.254  |
    | 10.0.0.5         |
    | ::ffff:127.0.0.1 |
    | fd00:ec2::254    |

@REQ-WHK-007
Scenario: Redirects are not followed
  Given the receiver answers 302 to "https://other.example.net/"
  When the worker sends a delivery
  Then the reason is "redirect" and "other.example.net" is not called

@REQ-WHK-003
Scenario: Webhooks are off
  Given the operator allows no webhook host
  When I create a webhook in "shop"
  Then the response status is 409 with the problem type "webhooks-disabled"

@REQ-WHK-001
Scenario: The sixth webhook
  Given "shop" has 5 webhooks
  When I create a webhook in "shop"
  Then the response status is 409

@REQ-WHK-008
Scenario: See what was sent
  Given a delivery of 31 days ago and one of today that got 503
  When the worker has cleaned up and I list the deliveries
  Then only today's is listed, with status code 503

@REQ-WHK-009
Scenario: A deleted project leaves no webhooks
  Given "shop" is archived and has a webhook with deliveries
  When the project is deleted for good
  Then its webhooks, deliveries and their jobs are gone

@REQ-WHK-010
Scenario: The settings page
  Given "shop" has the webhook "relay"
  When I open the settings of "shop" as a "viewer"
  Then I see "relay" with its host and no action to change it

@REQ-WHK-011
Scenario: An address change leaves a trace
  When I change only the path of the address of "relay"
  Then the change history shows a change of the webhook "relay" without the address
```

## API diff

Six operations. All are added to `api/openapi.yaml`:

```yaml
  /projects/{projectId}/webhooks:
    parameters:
      - $ref: '#/components/parameters/ProjectId'
    get:
      operationId: listWebhooks
      summary: List the webhooks of a project, by name
      x-roles: [viewer, user]
      parameters:
        - $ref: '#/components/parameters/Limit'
        - $ref: '#/components/parameters/Cursor'
      responses:
        '200': { description: A page of webhooks, content: { application/json: { schema: { $ref: '#/components/schemas/WebhookPage' } } } }
        # 400, 401, 404, 429 as on listServices
    post:
      operationId: createWebhook
      summary: Send releases of a project to an address. The secret is shown once.
      description: |
        Needs a logged-in session (JWT, or dev mode). A request authenticated with an API key is rejected with 403.
        The host must be allowed by the operator (422). If no host is allowed, the answer is 409 with the problem type
        `https://tracersaurus.dev/problems/webhooks-disabled`. A project has at most 5 webhooks (409).
      security:
        - oidc: []
      x-roles: [user]
      requestBody:
        required: true
        content:
          application/json:
            schema: { $ref: '#/components/schemas/WebhookCreate' }
            example: { name: release-relay, url: 'https://hooks.example.com/t/abc', events: [release.recorded, release.rolledBack, release.corrected] }
      responses:
        '201':
          description: Created
          headers:
            ETag: { $ref: '#/components/headers/ETag' }
            Location: { $ref: '#/components/headers/Location' }
          content: { application/json: { schema: { $ref: '#/components/schemas/WebhookCreated' } } }
        # 400, 401, 403, 404, 409, 422, 429 as on createService
  /webhooks/{webhookId}:
    parameters:
      - $ref: '#/components/parameters/WebhookId'   # new, like ServiceId
    get:
      operationId: getWebhook
      summary: Get a webhook
      x-roles: [viewer, user]
      # 200 Webhook with ETag; 401, 404, 429
    patch:
      operationId: updateWebhook
      summary: Rename a webhook, change its address or events, or switch it on or off
      description: Needs a logged-in session, as createWebhook.
      security:
        - oidc: []
      x-roles: [user]
      parameters:
        - $ref: '#/components/parameters/IfMatch'
      # body WebhookUpdate; 200 Webhook with ETag; 400, 401, 403, 404, 409, 412, 422, 428, 429 as on updateService
    delete:
      operationId: deleteWebhook
      summary: Delete a webhook and its deliveries
      description: Needs a logged-in session, as createWebhook.
      security:
        - oidc: []
      x-roles: [user]
      # 204; 401, 403, 404, 429
  /webhooks/{webhookId}/deliveries:
    parameters:
      - $ref: '#/components/parameters/WebhookId'
    get:
      operationId: listWebhookDeliveries
      summary: List what was sent in the last 30 days, newest first
      x-roles: [viewer, user]
      # Limit, Cursor; 200 WebhookDeliveryPage; 400, 401, 404, 429
```

```yaml
    WebhookEventType:
      type: string
      enum: [release.recorded, release.rolledBack, release.corrected]
    WebhookCreate:
      type: object
      additionalProperties: false
      required: [name, url, events]
      properties:
        name: { $ref: '#/components/schemas/Name' }
        url: { type: string, maxLength: 2000, description: An https address. Never returned. }
        events: { type: array, minItems: 1, maxItems: 3, uniqueItems: true, items: { $ref: '#/components/schemas/WebhookEventType' } }
        active: { type: boolean, default: true }
    WebhookUpdate:
      type: object
      additionalProperties: false
      minProperties: 1
      properties:
        name: { $ref: '#/components/schemas/Name' }
        url: { type: string, maxLength: 2000, description: An https address. Never returned. }
        events: { type: array, minItems: 1, maxItems: 3, uniqueItems: true, items: { $ref: '#/components/schemas/WebhookEventType' } }
        active: { type: boolean }
    Webhook:
      type: object
      additionalProperties: false
      required: [id, projectId, name, host, events, active, audit]
      properties:
        id: { $ref: '#/components/schemas/Id' }
        projectId: { $ref: '#/components/schemas/Id' }
        name: { $ref: '#/components/schemas/Name' }
        host: { type: string, description: Host and port of the address. The rest is not returned. }
        events: { type: array, items: { $ref: '#/components/schemas/WebhookEventType' } }
        active: { type: boolean }
        pausedAt:
          description: Set when the webhook switched itself off after 3 failed deliveries in a row.
          allOf: [{ $ref: '#/components/schemas/Timestamp' }]
        audit: { $ref: '#/components/schemas/Audit' }
    WebhookCreated:
      type: object
      additionalProperties: false
      required: [webhook, secret]
      properties:
        webhook: { $ref: '#/components/schemas/Webhook' }
        secret: { type: string, description: Checks the signatures. Shown once. }
    WebhookPage:
      type: object
      additionalProperties: false
      required: [items]
      properties:
        items: { type: array, items: { $ref: '#/components/schemas/Webhook' } }
        nextCursor: { type: string }
    WebhookDelivery:
      type: object
      additionalProperties: false
      required: [id, type, stageEventId, state, attempts, createdAt]
      properties:
        id: { $ref: '#/components/schemas/Id' }
        type: { $ref: '#/components/schemas/WebhookEventType' }
        stageEventId: { $ref: '#/components/schemas/Id' }
        state: { type: string, enum: [waiting, succeeded, failed] }
        attempts: { type: integer, minimum: 0 }
        lastStatusCode: { type: integer }
        lastError: { type: string, enum: [status, redirect, timeout, connectionFailed, certificateNotTrusted, addressNotAllowed, switchedOff, queueFull] }
        createdAt: { $ref: '#/components/schemas/Timestamp' }
        finishedAt: { $ref: '#/components/schemas/Timestamp' }
    WebhookDeliveryPage:
      type: object
      additionalProperties: false
      required: [items]
      properties:
        items: { type: array, items: { $ref: '#/components/schemas/WebhookDelivery' } }
        nextCursor: { type: string }
```

`ChangeEntity` gets the value `webhook`.

`api/mcp-tools.json` gets two read tools, `requiredRole: viewer`, `readOnlyHint: true`:

| Tool | REST | Arguments |
| --- | --- | --- |
| `list_webhooks` | `GET /projects/{projectId}/webhooks` | `projectId` (required), `limit`, `cursor` |
| `list_webhook_deliveries` | `GET /webhooks/{webhookId}/deliveries` | `webhookId` (required), `limit`, `cursor` |

`getWebhook` has no tool, because the list returns the same fields.

## Database

Migration `2027-01-07-000000_webhooks`, expand only:

* `webhooks`: `tenant_id`, `id`, `project_id`, `name` (unique per project), `url`, `host`, `url_changed_at`, `events text[]`, `active`, `paused_at`, `failures_in_a_row`, audit columns.
* `webhook_deliveries`: `tenant_id`, `id`, `webhook_id` (cascade), `stage_event_id`, `type`, `state`, `attempts`, `last_status_code`, `last_error`, `created_at`, `finished_at`; index on `(tenant_id, webhook_id, created_at DESC, id)`.
* Both with forced row-level security and foreign keys that include the tenant.
* `jobs.kind` also accepts `deliver_webhook`, and `jobs` gets an index on due jobs of that kind, so neither kind scans past the other. Delivery jobs are stored with `max_attempts` 10; the default stays 5.
* `record_change` is replaced: it names a webhook in the subject, and `change_fields` leaves out `url` and `failures_in_a_row`. A trigger on `webhooks` records changes as entity `webhook`.
* `purge_project` also deletes the project's webhooks, deliveries and their jobs.
* `purge_webhook_deliveries(max_rows)`, run by the worker in batches like `purge_change_log`: deliveries older than 30 days and finished `deliver_webhook` jobs older than 7. It takes no other argument, so the worker role gains no wider right.
* `down.sql` deletes the `deliver_webhook` jobs, then the tables, and restores the functions.

## Where the code goes

* Application: use cases for the five operations; ports for the store, the address policy and the secret derivation.
* Infrastructure: the store; `stage_events::insert`, which both write paths share, adds the deliveries and jobs; a delivery worker that claims `deliver_webhook` jobs in its own loop with the limits above, through a `WebhookSender` port. The SBOM loop claims only `parse_sbom`, as now.
* `apps/service`: the sender (hyper and rustls, as for the key set; an HTTP client is not allowed in inner layers), HMAC, the settings `webhook_allowed_hosts`, `webhook_private_hosts` and `webhook_signing_key`. The TLS setup of `jwks.rs` moves to a shared module, unchanged.
* Helm: the three settings for service and worker, the key from a Secret. The guide asks operators to limit the worker's egress with a network policy as well; the chart has no egress policy today.
* Metrics: deliveries succeeded, retried and failed.

**Rollout.** Migration first, then service and worker. An old worker ignores the new job kind. Releases recorded by an old service pod during the update send nothing; the operator allows hosts after the update, so this affects nobody the first time.

## Dependency (needs approval)

Two direct dependencies of `apps/service`, only for the signature:

| Crate | Why | License | State |
| --- | --- | --- | --- |
| `hmac` 0.13, default features off | HMAC-SHA256 for the signature and the derived secret | MIT OR Apache-2.0 | RustCrypto project; already in `Cargo.lock` through `jsonwebtoken` and `postgres-protocol` |
| `sha2` 0.11, default features off | the hash for it | MIT OR Apache-2.0 | same |

No crate is added to the build. No existing direct dependency offers HMAC. `ring` could do it, but `backend/deny.toml` allows it only through rustls. Base64 is a few lines next to the encoder in the API crate. `cargo deny` and `cargo audit` are run again when they are added.

## UI

Project settings get a section "Webhooks": a table (name, host, events, on/off, last delivery), a dialog to add or change one, and a panel with the deliveries. After creation the secret is shown once with a copy button, like an API key. When webhooks are off, the section says that an operator has to allow hosts.

## Test-first order

1. Address policy (shape, allowlist, resolved addresses) and signature, against published Standard Webhooks test vectors.
2. Use cases (scenarios run in the existing BDD harness of `crates/api`, except those of the worker); then the store: same transaction, repeated calls, purge, row-level security, no address in history or logs.
3. The worker scenarios (REQ-WHK-005 to 008) as named tests in `apps/service`, against a local TLS receiver: success, 503, timeout, redirect, untrusted certificate, private address, retry and final failure, SBOM jobs and another tenant's deliveries next to a stuck receiver.
4. Contract, role, session-only and cross-tenant tests for every operation and both tools; then the UI.

## Not included

Sending a delivery again by hand, a test message, new secrets without creating the webhook again, tenant-wide webhooks, other event types, message templates.

## Proposed ADR 0028: Outbound webhooks

* Status: Proposed
* Approver: —

**Context.** Other systems want to be told about releases. The only outbound call today is to the identity provider, whose address the operator sets. Webhooks call addresses that users enter.

**Options.**

* **A. Webhooks sent by the worker, to hosts the operator allows.** Reuses the job queue (ADR 0006) and TLS (ADR 0017). The operator has to act before a new host works.
* **B. As A, but any public host.** Easier for users. Every user of a tenant can make the server call any address on the internet, and the address filter is the only defense against reaching internal systems.
* **C. No outbound calls: a feed that others poll** (`GET /stage-events?since=…`). No new trust boundary. Every consumer needs a poller and an API key, and is told late.
* **D. A message broker.** A second system to run; rejected in ADR 0006 for the same reason.

**Recommendation.** A. Signing secrets are derived from an operator key instead of stored; the alternative, storing them encrypted, needs the same key and an encryption scheme on top.

**Consequences.** The worker needs egress to the allowed hosts. Release data leaves the system, to hosts the operator allowed and a `user` chose. Three new settings must match between service and worker. Addresses are stored in clear text; encrypting them would need key handling that nothing else in the product has, so the risk is accepted with the ADR. In `security.md`, the outbound rule in A01 is extended from work-item calls to webhooks.
