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
trap cleanup EXIT
helix start prv >"$LOG_DIR/start.log" 2>&1
helix query prv --file examples/helix-query.json >"$LOG_DIR/query.json" 2>&1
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
