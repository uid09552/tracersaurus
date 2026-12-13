#!/usr/bin/env bash
# Dependency-direction check for the backend layers (task T1.1, guardrail G7).
#
# Usage: check-layers.sh [METADATA_JSON]
#   With no argument it runs `cargo metadata --no-deps` in backend/.
#
# Rules (docs/guardrails/architecture.md, "Stack and layering"): dependencies
# point inward. Every workspace crate must be listed below; each may depend only
# on the workspace crates it lists, and never on the banned external crates.
# Dev-dependencies are not checked (tests may use tokio and friends).
set -euo pipefail

if [ $# -ge 1 ]; then
  meta="$(cat "$1")"
else
  meta="$(cd "$(dirname "$0")/.." && cargo metadata --format-version 1 --no-deps --offline 2>/dev/null ||
    cargo metadata --format-version 1 --no-deps)"
fi

rules='{
  "tracersaurus-domain": {
    "workspace": [],
    "banned": ["axum", "tokio", "tower", "tower-http", "hyper", "diesel", "diesel-async", "diesel_migrations", "sqlx", "clap", "tracing-subscriber"]
  },
  "tracersaurus-application": {
    "workspace": ["tracersaurus-domain"],
    "banned": ["axum", "tower", "tower-http", "hyper", "diesel", "diesel-async", "diesel_migrations", "sqlx", "clap", "tracing-subscriber"]
  },
  "tracersaurus-infrastructure": {
    "workspace": ["tracersaurus-domain", "tracersaurus-application"],
    "banned": ["axum", "tower-http", "hyper", "clap"]
  },
  "tracersaurus-api": {
    "workspace": ["tracersaurus-domain", "tracersaurus-application"],
    "banned": ["diesel", "diesel-async", "diesel_migrations", "sqlx", "clap"]
  },
  "tracersaurus": { "composition_root": true }
}'

violations="$(jq -r --argjson rules "$rules" '
  (.workspace_members) as $ids
  | [.packages[] | select(.id as $id | $ids | index($id))] as $ws
  | ($ws | map(.name)) as $wsnames
  | $ws[]
  | . as $p
  | ($rules[$p.name]) as $r
  | if $r == null then
      "\($p.name): not a known layer; add it to the rules in scripts/check-layers.sh"
    elif ($r.composition_root // false) then
      empty
    else
      $p.dependencies[]
      | select(.kind == null or .kind == "build")
      | .name as $d
      | if ($wsnames | index($d)) then
          (if ($r.workspace | index($d)) then empty
           else "\($p.name) -> \($d): a layer may not depend on this workspace crate" end)
        elif ($r.banned | index($d)) then
          "\($p.name) -> \($d): banned in this layer"
        else empty end
    end
' <<<"$meta")"

if [ -n "$violations" ]; then
  echo "Dependency-direction check failed:"
  sed 's/^/  /' <<<"$violations"
  exit 1
fi
echo "dependency-direction check: OK"
