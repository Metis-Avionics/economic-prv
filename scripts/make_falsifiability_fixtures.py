"""Create deterministic, synthetic long-form forecasting evidence fixtures."""
from __future__ import annotations
import csv, json
from pathlib import Path

VARIABLES = ["employment", "wages", "housing", "inflation", "migration", "output", "interest_rate", "public_services"]
HORIZONS = [1, 4, 8]
MODELS = ["wave", "seasonal_naive", "VAR", "ETS_or_ARIMA", "linear_state_space"]

def rows(kind):
    result = []
    for variable in VARIABLES:
        for horizon in HORIZONS:
            for origin in range(1, 9):
                observed = float(origin + horizon / 10)
                if kind == "supported": errors = {"wave": 0.02, **{model: 0.8 + horizon / 20 for model in MODELS[1:]}}
                elif kind == "falsified": errors = {"wave": 1.2 if variable == "housing" and horizon == 8 else 0.1, **{model: 0.8 for model in MODELS[1:]}}
                else: errors = {"wave": 0.2}
                for model, error in errors.items():
                    result.append({"timestamp": f"2020-{origin:02d}", "split": "test", "observed": observed, "forecast": observed - error, "model": model, "horizon": horizon, "variable": variable, "leakage_status": "pass", "parameter_count": 1})
    return result

def main():
    target = Path(__file__).parent.parent / "evidence" / "synthetic"
    target.mkdir(parents=True, exist_ok=True)
    for kind in ("supported", "falsified", "inconclusive"):
        path = target / f"wave-{kind}.json"
        path.write_text(json.dumps({"predictions": rows(kind)}, indent=2), encoding="utf-8")
        if kind != "inconclusive":
            with (target / f"wave-{kind}.csv").open("w", newline="", encoding="utf-8") as handle:
                writer = csv.DictWriter(handle, fieldnames=rows(kind)[0]); writer.writeheader(); writer.writerows(rows(kind))
if __name__ == "__main__": main()
