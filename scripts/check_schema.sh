#!/usr/bin/env bash
# check_schema.sh — verify the checked-in HelixDB contract and query agree.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SCHEMA="$ROOT/SCHEMA.md"
EXPECTED_LABELS=("SimulationCase" "StateVector" "ShockSpec" "MonteCarloPath" "PolicyDecision" "EvaluationResult")
EXPECTED_EDGES=("HAS_STATE" "SHOCKED_WITH" "SIMULATED" "POLICY_APPLIED" "EVALUATED_AS")
missing=0
for label in "${EXPECTED_LABELS[@]}"; do
  if ! grep -q "$label" "$SCHEMA"; then
    echo "SCHEMA.md missing label: $label" >&2
    missing=$((missing + 1))
  fi
done
if ! grep -q '"type": "read"' "$ROOT/examples/helix-query.json" ||
   ! grep -q '"label": "SimulationCase"' "$ROOT/examples/helix-query.json"; then
  echo "helix query contract does not contain the SimulationCase read" >&2
  missing=$((missing + 1))
fi
for edge in "${EXPECTED_EDGES[@]}"; do
  if ! grep -q "$edge" "$SCHEMA"; then
    echo "SCHEMA.md missing edge: $edge" >&2
    missing=$((missing + 1))
  fi
done
if [ "$missing" -gt 0 ]; then
  echo "schema check: $missing missing entries" >&2
  exit 1
fi
echo "schema check: all ${#EXPECTED_LABELS[@]} labels + ${#EXPECTED_EDGES[@]} edges present"
