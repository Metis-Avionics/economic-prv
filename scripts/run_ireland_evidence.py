"""Run frozen/latest Irish evidence and always emit an auditable conclusion."""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path


def _decision(path: Path, operational: str, diagnostic: str, errors: list[str], vintage: str) -> None:
    path.mkdir(parents=True, exist_ok=True)
    payload = {
        "operational_conclusion": operational,
        "diagnostic_decision": diagnostic,
        "vintage": vintage,
        "retrieved_at": datetime.now(timezone.utc).isoformat(),
        "errors": errors,
        "causal_claim": False,
        "interpretation": "Unsupported means this run provides no support; it is not causal proof or direct falsification.",
    }
    (path / "decision.json").write_text(json.dumps(payload, indent=2), encoding="utf-8")
    (path / "report.md").write_text(
        "# Irish falsifiability evidence\n\n"
        f"Operational conclusion: **{operational}**\n\n"
        f"Diagnostic decision: **{diagnostic}**\n\n"
        + "\n".join(f"- {error}" for error in errors)
        + "\n\nThis is predictive evidence, not a causal claim.\n",
        encoding="utf-8",
    )


def run_one(manifest: Path, config: Path, root: Path, vintage: str) -> dict:
    output = root / vintage
    raw = root / f"raw-{vintage}"
    evidence = output / "forecast_rows.csv"
    try:
        retrieval = subprocess.run(
            [sys.executable, "scripts/ireland_evidence.py", "--manifest", str(manifest),
             "--raw-dir", str(raw), "--output-dir", str(output), "--vintage", vintage],
            check=False, capture_output=True, text=True,
        )
        if retrieval.returncode:
            detail = (retrieval.stderr or retrieval.stdout).strip().splitlines()
            raise RuntimeError(detail[-1] if detail else f"retrieval exited {retrieval.returncode}")
        if not evidence.exists(): raise RuntimeError("forecast_rows.csv was not produced")
        subprocess.run(
            [sys.executable, "scripts/analyze_falsifiability.py", "--evidence", str(evidence),
             "--config", str(config), "--output-dir", str(output / "analysis")], check=True,
        )
        analysis = json.loads((output / "analysis" / "decision.json").read_text(encoding="utf-8"))
        diagnostic = analysis.get("decision", "Inconclusive")
        operational = "Supported" if diagnostic == "Supported" else "Unsupported"
        _decision(output, operational, diagnostic, analysis.get("errors", []), vintage)
        return {"vintage": vintage, "operational_conclusion": operational, "diagnostic_decision": diagnostic}
    except Exception as exc:  # noqa: BLE001 - the artifact must record ingestion failures
        message = f"official evidence run failed: {type(exc).__name__}: {exc}"
        _decision(output, "Unsupported", "Inconclusive", [message], vintage)
        return {"vintage": vintage, "operational_conclusion": "Unsupported", "diagnostic_decision": "Inconclusive", "errors": [message]}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--manifest", default="examples/ireland-data-manifest.json")
    parser.add_argument("--config", default="specs/falsifiability.toml")
    parser.add_argument("--output-root", default="artifacts/ireland")
    args = parser.parse_args()
    root = Path(args.output_root)
    results = [run_one(Path(args.manifest), Path(args.config), root, vintage) for vintage in ("frozen", "latest")]
    (root / "run-summary.json").write_text(json.dumps({"runs": results}, indent=2), encoding="utf-8")
    print(json.dumps({"runs": results}, indent=2))


if __name__ == "__main__": main()
