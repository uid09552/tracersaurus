# Design: resend a webhook delivery and send a test message (#293)

Status: **awaiting approval.** Two API operations, one migration, one **breaking** response change.

## API

| Operation | Does |
| --- | --- |
| `POST /webhooks/{webhookId}/deliveries/{deliveryId}/resend` (`resendWebhookDelivery`) | A `failed` delivery becomes `waiting` with 0 attempts. Same delivery ID, so the same `webhook-id`, and the same stage event. 202. |
| `POST /webhooks/{webhookId}/test` (`testWebhook`) | Stores a delivery of type `webhook.test`. 202. |

* Both: role `user` **in a session**, as for other webhook changes; `viewer` and API keys 403; another tenant 404.
* Webhook switched off: 409, nothing is switched on. Resend of a delivery that is not `failed`: 409. A full queue (1000 waiting): 409.
* At most 5 test messages and resends together per webhook and minute: 429.
* A test message is tried **once**, so the result shows soon, and never switches the webhook off. A resend follows the normal retry rules.
* The address is checked at every send, as for any delivery.
* Test body: `{"type": "webhook.test", "timestamp": …, "data": {"project": {…}, "webhook": {…}}}`.

**Breaking:** a test delivery has no stage event, so `WebhookDelivery.stageEventId` is no longer required, and its `type` gets a new schema `WebhookDeliveryType` (the three event types and `webhook.test`). `WebhookEventType`, which subscriptions use, stays unchanged. The API rules say not to break v1 in place; approving this design approves that exception, with the label `api-breaking-approved` on the PR.

## Worker

* A test delivery is loaded without a stage event (today the load joins `stage_events` and would drop it).
* Its single attempt is decided by the delivery type, not by `DELIVERY_ATTEMPTS_MAX`. Its failure does not count toward switching the webhook off, and its success does not reset that count.
* A resent delivery, also a resent failed test, follows the rules of its type.

No MCP tools, for the reason in [webhooks.md](webhooks.md): a tool call driven by free text must not cause outbound calls.

## Database (migration, expand only)

`webhook_deliveries`: `stage_event_id` nullable, type check extended, check that only `webhook.test` has no event. `webhooks`: `last_tested_at`, `last_resent_at`, so that the change history records both actions (without the address), and `manual_window_started_at`, `manual_count` for the minute limit, updated under the lock of the webhook row so that repeated and concurrent calls all count.

## Requirements

| ID | Requirement |
| --- | --- |
| REQ-WHK-012 | A `user` in a session resends a failed delivery with the same message ID; refusals as above; the action is in the audit log and change history. |
| REQ-WHK-013 | A `user` in a session sends a test message of its own type, tried once, at most 5 test messages and resends per minute. |

REQ-WHK-010 gains "resend" and "send test message" in the UI. Scenarios: resend succeeds with the same ID and a valid signature; resend of a succeeded delivery, switched-off webhook, viewer, API key, other tenant; test message delivered; sixth in a minute gets 429.
