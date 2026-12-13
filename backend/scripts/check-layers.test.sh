#!/usr/bin/env bash
# Tests for check-layers.sh (task T1.1). Run by `make -C backend layers`.
# Each case feeds a small `cargo metadata` document and checks the exit status.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
check="$here/check-layers.sh"
fails=0

# pkg NAME DEP...   one workspace package; a DEP is "name" or "name:dev"
pkg() {
  local name="$1"; shift
  local deps="" d kind
  for d in "$@"; do
    kind=null
    case "$d" in *:dev) kind='"dev"'; d="${d%:dev}" ;; esac
    deps+="${deps:+,}{\"name\":\"$d\",\"kind\":$kind}"
  done
  printf '{"name":"%s","id":"%s","dependencies":[%s]}' "$name" "$name" "$deps"
}

# case NAME WANT PACKAGE...
case_() {
  local name="$1" want="$2"; shift 2
  local pkgs ids p
  pkgs="$(IFS=,; echo "$*")"
  ids="$(for p in "$@"; do jq -r .id <<<"$p"; done | jq -R . | jq -sc .)"
  printf '{"packages":[%s],"workspace_members":%s}' "$pkgs" "$ids" >"$tmp/meta.json"
  "$check" "$tmp/meta.json" >"$tmp/out" 2>&1
  local got=$?
  if [ "$got" -eq "$want" ]; then echo "ok   $name"; else echo "FAIL $name (exit $got, want $want)"; sed 's/^/     /' "$tmp/out"; fails=$((fails + 1)); fi
}

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

D=tracersaurus-domain A=tracersaurus-application I=tracersaurus-infrastructure R=tracersaurus-api S=tracersaurus

good=(
  "$(pkg $D)"
  "$(pkg $A $D)"
  "$(pkg $I $D $A)"
  "$(pkg $R $D $A axum tower-http)"
  "$(pkg $S $D $A $I $R axum clap tokio)"
)
case_ "the layered workspace passes"                 0 "${good[@]}"
case_ "dev-dependencies are not checked"             0 "$(pkg $D tokio:dev)" "$(pkg $A $D)"
case_ "domain depending on application fails"        1 "$(pkg $D $A)" "$(pkg $A $D)"
case_ "domain depending on infrastructure fails"     1 "$(pkg $D $I)" "$(pkg $I)"
case_ "domain depending on tokio fails"              1 "$(pkg $D tokio)"
case_ "domain depending on axum fails"               1 "$(pkg $D axum)"
case_ "domain depending on diesel fails"             1 "$(pkg $D diesel)"
case_ "domain depending on clap fails"               1 "$(pkg $D clap)"
case_ "application depending on infrastructure fails" 1 "$(pkg $A $D $I)" "$(pkg $I $D)"
case_ "application depending on the REST adapter fails" 1 "$(pkg $A $R)" "$(pkg $R)"
case_ "application depending on axum fails"          1 "$(pkg $A axum)"
case_ "application depending on clap fails"          1 "$(pkg $A clap)"
case_ "infrastructure depending on the REST adapter fails" 1 "$(pkg $I $R)" "$(pkg $R)"
case_ "REST adapter depending on infrastructure fails" 1 "$(pkg $R $I)" "$(pkg $I)"
case_ "REST adapter depending on diesel fails"       1 "$(pkg $R diesel-async)"
case_ "an unclassified workspace crate fails"        1 "$(pkg tracersaurus-extra)"

if [ "$fails" -ne 0 ]; then echo "$fails layer-check test(s) failed"; exit 1; fi
echo "layer-check tests: all passed"
