# Guide: recording releases from a pipeline

A CI job can tell Tracersaurus that a version reached a stage with an API key and one call:

```sh
curl --fail-with-body -X POST "$TRACERSAURUS_URL/api/v1/releases" \
  -H "X-API-Key: $TRACERSAURUS_API_KEY" \
  -H 'Content-Type: application/json' \
  -d '{"project": "shop", "service": "payment-gateway", "version": "2.4.0", "stage": "prod"}'
```

The page of a service has this command filled in, under "API snippets".

## One call: `registerRelease`

| Field | Required | Meaning |
| --- | --- | --- |
| `project` | yes | Name or ID of an existing project. The ID survives a rename. |
| `service` | yes | Name of the service, case-sensitive. Created if the project does not have it, so a typo creates a service. |
| `version` | yes | Version string. Created if the service does not have it. |
| `stage` | no | Name (any case) or ID of an active stage. Without it only the version is registered. |
| `date` | no | `YYYY-MM-DD` in UTC. Today when left out. A plan needs it. |
| `kind` | no | `released` (default) or `planned`. |
| `releaseNotes`, `tags` | no | Only what is sent changes. |

The answer is the version with the state of every stage: 201 if the call created the version, 200 otherwise.

* **Repeating the call is safe** and records nothing new, unless the version was rolled back from the stage in between (see below). It needs no `Idempotency-Key`.
* **Leave out `date`** when you record a release as it happens. A job that sends its own current date gets 409 when it runs again the next day.
* **409** also means: the stage was released on another date (`stage-already-released`; correct it with `recordStageEvent` and `supersedes`), a plan for a skipped stage, or an archived project, service or version. Nothing is restored.
* **422** lists every wrong field. For an unknown stage, `allowed` names the active ones.
* A refused call stores nothing.
* Release notes and tags that are sent again overwrite edits made in the UI since.
* **After a rollback** (a `rolledBack` stage event), a call without `date` or with today's records the release again: the version is published to the stage. A call with the date of an earlier release records nothing. So a call *without* a date that is only retried after a rollback publishes the version again, because it says "released now". That is right if the job really deploys. If it may be a mere retry, send `date`: the retry is then safe on the day of its release.

## Two calls: the script

Use the two older calls if you need the exact release time (`actualAt`) or already work with IDs. [`deploy/pipeline/record-release.sh`](../../deploy/pipeline/record-release.sh) does both; [`deploy/pipeline/github-actions.example.yml`](../../deploy/pipeline/github-actions.example.yml) shows it in GitHub Actions.

## What you need

* **An API key** with role `user`. Create it with `POST /me/api-keys` while signed in (a key cannot create keys); the secret `trsk_<id>_<secret>` is shown once. Keep it in your CI's secret store. It is sent as `X-API-Key`. The key is never stronger than its owner, expires within a year (rotate it before), and stops working if its owner has not logged in for 30 days.
* **IDs**, for the script only: `SERVICE_ID` of the service and `STAGE_ID` of the stage the version reached (`GET /projects/{id}/services`, `GET /projects/{id}/stages`).
* `curl` on the runner; the script also needs `jq`.

## The two calls

1. `PUT /api/v1/services/{serviceId}/versions/{version}` (`putServiceVersion`): creates the version (201) or updates notes and tags (200). Safe to repeat. An archived version answers 409 `version-archived`, and the script stops.
2. `POST /api/v1/service-versions/{id}/stage-events` (`recordStageEvent`) with `{"stageId": …, "kind": "released"}` and an `Idempotency-Key`. The script derives the key from service, version, stage and time, so re-running the job returns the first event (200). A different release time for a stage that is released and not rolled back is 409: correct it with a superseding event in the UI. To record a rollback, send `{"stageId": …, "kind": "rolledBack", "reason": …}` with its own `Idempotency-Key`.

In both forms, the events of a key are recorded with the key's ID as the actor and the source `ci`.

## Variables of the script

| Variable | Required | Meaning |
| --- | --- | --- |
| `TRACERSAURUS_URL` | yes | Base URL without `/api/v1`. https; http only for localhost. |
| `TRACERSAURUS_API_KEY` | yes | The key, from a secret. |
| `SERVICE_ID`, `STAGE_ID`, `VERSION` | yes | What was released. |
| `RELEASE_NOTES` | no | Markdown for the version. |
| `TAGS_JSON` | no | JSON object of string tags, for example commit and pipeline URL. |
| `ACTUAL_AT` | no | RFC 3339 release time; the server time when omitted. |

Exit code 0 is done (also for a replay), 1 means the server refused (the HTTP status and the start of the answer are printed), 2 is a usage error.

## Keeping the key secret

The script hands the key to `curl` through a config file, so it is not in the process list, and it never prints it. Do not enable shell tracing (`set -x`) around it and do not echo the variable. If a key leaks, revoke it (`DELETE /me/api-keys/{id}`).

## SBOM

Upload the SBOM of the version with `uploadSbom` after step 1; the worker parses it in the background. The script does not do this yet.
