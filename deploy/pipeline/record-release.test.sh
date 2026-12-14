#!/usr/bin/env bash
# Self-test of deploy/pipeline/record-release.sh against a stub `curl`: the calls it makes,
# the idempotency key, the exit codes, and that the API key never reaches argv or output.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fails=0
KEY="trsk_abcdefghijkl_SECRETSECRETSECRETSECRETSECRETSECRETSECRET22"

mkdir -p "$work/bin"
cat >"$work/bin/curl" <<'STUB'
#!/usr/bin/env bash
# Records each call; answers with the next line of $STUB_DIR/responses ("<status> <json>").
n=$(($(cat "$STUB_DIR/count" 2>/dev/null || echo 0) + 1))
echo "$n" >"$STUB_DIR/count"
out=""
cfg=""
data=""
args=("$@")
for ((i = 0; i < ${#args[@]}; i++)); do
  case "${args[i]}" in
    -o) out="${args[i + 1]}" ;;
    --config | -K) cfg="${args[i + 1]}" ;;
    --data-binary | -d) data="${args[i + 1]}" ;;
  esac
done
printf '%s\n' "$*" >>"$STUB_DIR/argv"
[ -n "$cfg" ] && cat "$cfg" >>"$STUB_DIR/config"
case "$data" in @*) cat "${data#@}" >>"$STUB_DIR/bodies" ;; *) printf '%s' "$data" >>"$STUB_DIR/bodies" ;; esac
echo >>"$STUB_DIR/bodies"
line="$(sed -n "${n}p" "$STUB_DIR/responses")"
status="${line%% *}"
printf '%s' "${line#* }" >"$out"
printf '%s' "$status"
STUB
chmod +x "$work/bin/curl"

run() { # run NAME EXPECTED_EXIT "responses" [env...]
  local name="$1" want="$2" responses="$3"
  shift 3
  rm -rf "$work/stub" && mkdir -p "$work/stub"
  printf '%s\n' "$responses" >"$work/stub/responses"
  env -i PATH="$work/bin:/usr/bin:/bin" STUB_DIR="$work/stub" HOME="$work" \
    TRACERSAURUS_URL="https://tracer.example.com" TRACERSAURUS_API_KEY="$KEY" \
    SERVICE_ID="11111111-1111-4111-8111-111111111111" STAGE_ID="22222222-2222-4222-8222-222222222222" \
    VERSION="2.4.0+build.7" "$@" "$here/record-release.sh" >"$work/out" 2>&1
  local got=$?
  if [ "$got" -eq "$want" ]; then echo "ok   $name"; else
    echo "FAIL $name (exit $got, wanted $want)"
    cat "$work/out"
    fails=$((fails + 1))
  fi
}
check() { # check NAME COMMAND...
  local name="$1"
  shift
  if "$@"; then echo "ok   $name"; else echo "FAIL $name"; fails=$((fails + 1)); fi
}
has() { grep -qF -- "$2" "$work/stub/$1"; }
lacks() { ! grep -qF -- "$2" "$work/stub/$1"; }

VERSION_JSON='{"id":"33333333-3333-4333-8333-333333333333","version":"2.4.0+build.7"}'
EVENT_JSON='{"id":"44444444-4444-4444-8444-444444444444"}'

run "creates the version, then records the release" 0 "201 $VERSION_JSON
201 $EVENT_JSON"
check "the version is put with its string percent-encoded" has argv "/api/v1/services/11111111-1111-4111-8111-111111111111/versions/2.4.0%2Bbuild.7"
check "the release goes to the version's stage events" has argv "/api/v1/service-versions/33333333-3333-4333-8333-333333333333/stage-events"
check "the event is a released event for the stage" has bodies '"kind":"released"'
check "the event names the stage" has bodies '22222222-2222-4222-8222-222222222222'
check "an idempotency key is sent" has argv "Idempotency-Key: "
check "the API key is sent in X-API-Key through a config file" has config "X-API-Key: $KEY"
check "the API key is not in the arguments" lacks argv "SECRETSECRET"
check "the API key is not in the output" lacks ../out "SECRETSECRET"

run "an existing version (200) and a replayed event (200) are fine" 0 "200 $VERSION_JSON
200 $EVENT_JSON"

run "the same inputs give the same idempotency key" 0 "201 $VERSION_JSON
201 $EVENT_JSON"
first="$(grep -o 'Idempotency-Key: [^ ]*' "$work/stub/argv")"
run "again" 0 "201 $VERSION_JSON
201 $EVENT_JSON"
check "idempotency key is stable" test "$first" = "$(grep -o 'Idempotency-Key: [^ ]*' "$work/stub/argv")"

run "release notes and tags are sent with the version" 0 "201 $VERSION_JSON
201 $EVENT_JSON" TAGS_JSON='{"commit":"4f2a9c1"}' RELEASE_NOTES='## 2.4.0'
check "the tags are in the body" has bodies '"commit":"4f2a9c1"'
check "the notes are in the body" has bodies '"releaseNotes":"## 2.4.0"'

run "an archived version stops the pipeline" 1 "409 {\"type\":\"https://tracersaurus.dev/problems/version-archived\"}"
check "no event is recorded for an archived version" test "$(cat "$work/stub/count")" = 1
run "a rejected key (401) fails" 1 "401 {}"
run "a conflicting release (409) fails" 1 "201 $VERSION_JSON
409 {}"
run "a missing API key is a usage error" 2 "" TRACERSAURUS_API_KEY=
run "a missing stage is a usage error" 2 "" STAGE_ID=
run "a plain http URL is refused" 2 "" TRACERSAURUS_URL=http://tracer.example.com
run "plain http on localhost is allowed for a local stack" 0 "201 $VERSION_JSON
201 $EVENT_JSON" TRACERSAURUS_URL=http://localhost:8080
[ "$fails" -eq 0 ]
