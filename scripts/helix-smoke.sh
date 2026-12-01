#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"
LOG_DIR="${HELIX_LOG_DIR:-$ROOT/.helix-smoke}"
mkdir -p "$LOG_DIR"
cleanup() {
  if ! helix stop prv >"$LOG_DIR/stop.log" 2>&1; then
    helix logs prv >"$LOG_DIR/helix.log" 2>&1 || true
  fi
}
on_error() {
  status=$?
  echo "Helix smoke failed (exit $status); diagnostic logs follow:" >&2
  for log in "$LOG_DIR/start.log" "$LOG_DIR/query.json" "$LOG_DIR/stop.log" "$LOG_DIR/helix.log"; do
    if [[ -f "$log" ]]; then
      echo "--- $log ---" >&2
      sed -n '1,240p' "$log" >&2 || true
    fi
  done
  exit "$status"
}
trap on_error ERR
trap cleanup EXIT
helix start prv >"$LOG_DIR/start.log" 2>&1
query_ok=false
for attempt in $(seq 1 60); do
  if helix query prv --file examples/helix-query.json >"$LOG_DIR/query.json" 2>&1; then
    query_ok=true
    break
  fi
  sleep 2
done
if [[ "$query_ok" != true ]]; then
  echo "Helix query did not become ready after 120 seconds" >&2
  on_error
  exit 1
fi
python3 - <<'PY'
import json
from pathlib import Path
schema = Path("SCHEMA.md").read_text()
query = json.loads(Path("examples/helix-query.json").read_text())
labels = ["SimulationCase", "StateVector", "ShockSpec", "MonteCarloPath", "PolicyDecision", "EvaluationResult"]
edges = ["HAS_STATE", "SHOCKED_WITH", "SIMULATED", "POLICY_APPLIED", "EVALUATED_AS"]
assert all(label in schema for label in labels)
assert all(edge in schema for edge in edges)
assert query["operations"][0]["type"] == "read"
assert query["operations"][0]["label"] == "SimulationCase"
PY
