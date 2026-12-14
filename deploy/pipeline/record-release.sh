#!/usr/bin/env bash
# Records a release of one service version in Tracersaurus from a CI pipeline.
#
#   1. PUT  /services/{serviceId}/versions/{version}      (putServiceVersion, idempotent)
#   2. POST /service-versions/{id}/stage-events           (recordStageEvent, kind released)
#
# Needs curl and jq. Environment:
#   TRACERSAURUS_URL      base URL, https (http only for localhost), without /api/v1
#   TRACERSAURUS_API_KEY  an API key (CI secret); sent as X-API-Key, never printed
#   SERVICE_ID, STAGE_ID  IDs of the service and the stage that was reached
#   VERSION               version string, for example 2.4.0
# Optional: RELEASE_NOTES (markdown), TAGS_JSON (a JSON object of string tags),
#   ACTUAL_AT (RFC 3339; defaults to the server time).
# Exit codes: 0 done (also on a replay), 1 the server refused, 2 wrong usage.
set -euo pipefail

usage() {
  echo "record-release: $1" >&2
  exit 2
}

for name in TRACERSAURUS_URL TRACERSAURUS_API_KEY SERVICE_ID STAGE_ID VERSION; do
  [ -n "${!name:-}" ] || usage "$name is not set"
done
base="${TRACERSAURUS_URL%/}"
case "$base" in
  https://*) ;;
  http://localhost | http://localhost:* | http://127.0.0.1 | http://127.0.0.1:*) ;;
  *) usage "TRACERSAURUS_URL must be https (http is allowed for localhost only)" ;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# The key goes to curl through a config file, so it is not in the process list
# and, with no `set -x`, not in any output.
call() { # call METHOD URL BODY_FILE [extra curl args...]; prints the HTTP status
  local method="$1" url="$2" body="$3"
  shift 3
  curl -sS -o "$work/response" -w '%{http_code}' -X "$method" \
    --config <(printf 'header = "X-API-Key: %s"\n' "$TRACERSAURUS_API_KEY") \
    -H 'Content-Type: application/json' "$@" \
    --data-binary "@$body" "$url"
}

fail() { # fail STATUS WHAT
  echo "record-release: $2 failed with HTTP $1: $(head -c 500 "$work/response")" >&2
  exit 1
}

tags="${TAGS_JSON:-{\}}"
encoded="$(jq -rn --arg v "$VERSION" '$v | @uri')"
jq -cn --arg notes "${RELEASE_NOTES:-}" --argjson tags "$tags" \
  '(if $notes == "" then {} else {releaseNotes: $notes} end) + {tags: $tags}' >"$work/version.json"

status="$(call PUT "$base/api/v1/services/$SERVICE_ID/versions/$encoded" "$work/version.json")"
case "$status" in 200 | 201) ;; *) fail "$status" "creating the version" ;; esac
version_id="$(jq -r '.id' "$work/response")"
[ -n "$version_id" ] && [ "$version_id" != null ] || fail "$status" "reading the version id"

jq -cn --arg stage "$STAGE_ID" --arg at "${ACTUAL_AT:-}" \
  '{stageId: $stage, kind: "released"} + (if $at == "" then {} else {actualAt: $at} end)' >"$work/event.json"
# The same service, version, stage and time give the same key, so a re-run of the job is a replay.
key="$(printf '%s|%s|%s|%s' "$SERVICE_ID" "$VERSION" "$STAGE_ID" "${ACTUAL_AT:-}" | sha256sum | cut -c1-40)"
status="$(call POST "$base/api/v1/service-versions/$version_id/stage-events" "$work/event.json" \
  -H "Idempotency-Key: release-$key")"
case "$status" in 200 | 201) ;; *) fail "$status" "recording the release" ;; esac
echo "record-release: $VERSION released (HTTP $status)"
