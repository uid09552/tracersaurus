# Guide: recording releases from a pipeline

A CI job can tell Tracersaurus that a version reached a stage, with an API key and two calls. [`deploy/pipeline/record-release.sh`](../../deploy/pipeline/record-release.sh) does both; [`deploy/pipeline/github-actions.example.yml`](../../deploy/pipeline/github-actions.example.yml) shows it in GitHub Actions.

## What you need

* **An API key** with role `user`. Create it with `POST /me/api-keys` while signed in (a key cannot create keys); the secret `trsk_<id>_<secret>` is shown once. Keep it in your CI's secret store. It is sent as `X-API-Key`. The key is never stronger than its owner, expires within a year (rotate it before), and stops working if its owner has not logged in for 30 days.
* **IDs:** `SERVICE_ID` of the service and `STAGE_ID` of the stage the version reached (`GET /projects/{id}/services`, `GET /projects/{id}/stages`).
* `curl` and `jq` on the runner.

## The calls

1. `PUT /api/v1/services/{serviceId}/versions/{version}` (`putServiceVersion`): creates the version (201) or updates notes and tags (200). Safe to repeat. An archived version answers 409 `version-archived`, and the script stops.
2. `POST /api/v1/service-versions/{id}/stage-events` (`recordStageEvent`) with `{"stageId": …, "kind": "released"}` and an `Idempotency-Key`. The script derives the key from service, version, stage and time, so re-running the job returns the first event (200). A different release time for a stage that is already released is 409: correct it with a superseding event in the UI.

The events of a key are recorded with the key's ID as the actor and the source `ci`.

## Variables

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
