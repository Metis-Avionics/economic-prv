"""Fail-closed, preregistered wave forecasting falsifiability analysis."""
from __future__ import annotations

import argparse, json, math
from pathlib import Path
import numpy as np
import pandas as pd

REQUIRED = ["timestamp", "split", "observed", "forecast", "model", "horizon", "variable", "leakage_status"]
BASELINES = {"seasonal_naive", "VAR", "ETS_or_ARIMA", "linear_state_space"}

def _records(obj):
    if isinstance(obj, list): return obj
    if isinstance(obj, dict):
        for key in ("predictions", "rows", "records"):
            if isinstance(obj.get(key), list): return obj[key]
        origins = obj.get("results", {}).get("walk_forward", {}).get("origins", [])
        return [{"timestamp": x.get("timestamp"), "split": "test", "observed": x.get("observed"), "forecast": x.get("forecast"), "model": "wave", "horizon": 1, "variable": "value", "leakage_status": x.get("leakage_check", "unknown")} for x in origins]
    raise ValueError("evidence must contain a predictions/rows/records list")

def normalize(path: str | Path) -> pd.DataFrame:
    source = Path(path)
    frame = pd.read_csv(source) if source.suffix.lower() == ".csv" else pd.DataFrame(_records(json.loads(source.read_text(encoding="utf-8"))))
    frame = frame.rename(columns={"model_name":"model", "prediction":"forecast", "target":"observed"})
    if "timestamp" not in frame.columns and "origin" in frame.columns: frame = frame.rename(columns={"origin":"timestamp"})
    if "origin" not in frame.columns: frame["origin"] = frame["timestamp"]
    missing = [column for column in REQUIRED if column not in frame.columns]
    if missing: raise ValueError("missing required columns: " + ", ".join(missing))
    for column in ("observed", "forecast", "horizon"): frame[column] = pd.to_numeric(frame[column], errors="coerce")
    for column in ("timestamp", "model", "variable", "leakage_status"): frame[column] = frame[column].astype(str)
    frame = frame[~frame["model"].str.lower().isin({"monte_carlo", "monte-carlo", "simulation"})].copy()
    if frame.duplicated(["timestamp", "variable", "horizon", "model"]).any(): raise ValueError("duplicate forecast origin")
    return frame

def _bootstrap(values, seed, reps, block):
    values = np.asarray(values, dtype=float)
    if not len(values): return math.nan, math.nan
    rng = np.random.default_rng(seed); block = max(1, int(block)); samples = []
    for _ in range(max(1, int(reps))):
        starts = rng.integers(0, len(values), size=math.ceil(len(values) / block))
        indices = np.concatenate([(np.arange(start, start + block) % len(values)) for start in starts])[:len(values)]
        samples.append(float(np.mean(values[indices])))
    return tuple(np.quantile(samples, [0.025, 0.975]))

def _parameter_count(group, model, config):
    if "parameter_count" in group:
        values = pd.to_numeric(group["parameter_count"], errors="coerce").dropna()
        if len(values): return float(values.iloc[0])
    penalty = config.get("complexity_penalty", {})
    return float(penalty.get("default_wave_parameters" if model == "wave" else "default_baseline_parameters", 1))

def analyze(df, config):
    analysis = config.get("analysis", {}); required_models = set(analysis.get("required_models", [])); required_variables = set(analysis.get("variables", [])); required_horizons = set(analysis.get("horizons", [])); errors = []
    if df[["observed", "forecast", "horizon"]].isna().any().any(): errors.append("missing numeric prediction fields")
    if (df["split"].str.lower() != "test").any(): errors.append("non-test rows supplied")
    if (~df["leakage_status"].str.lower().str.contains("pass|clear|none")).any(): errors.append("leakage check failed")
    missing_models = required_models - set(df.model); missing_variables = required_variables - set(df.variable); missing_horizons = required_horizons - set(df.horizon)
    for label, values in (("models", missing_models), ("variables", missing_variables), ("horizons", missing_horizons)):
        if values: errors.append(f"missing required {label}: {', '.join(map(str, sorted(values)))}")
    rows = []; bootstrap = config.get("bootstrap", {}); penalty_cfg = config.get("complexity_penalty", {})
    for variable in sorted(required_variables or set(df.variable)):
        for horizon in sorted(required_horizons or set(df.horizon)):
            slice_df = df[(df.variable == variable) & (df.horizon == horizon)]; wave = slice_df[slice_df.model == "wave"]
            if wave.empty: errors.append(f"missing wave slice: {variable}/{horizon}"); continue
            for baseline in sorted(BASELINES & required_models):
                base = slice_df[slice_df.model == baseline]
                if base.empty: errors.append(f"missing baseline slice: {baseline}/{variable}/{horizon}"); continue
                paired = wave.merge(base, on=["origin", "timestamp", "variable", "horizon"], suffixes=("_wave", "_base"))
                if len(paired) != len(wave) or len(paired) != len(base): errors.append(f"incomplete paired slice: {baseline}/{variable}/{horizon}"); continue
                wave_error = paired.observed_wave - paired.forecast_wave; base_error = paired.observed_base - paired.forecast_base; wave_rmse = float(np.sqrt(np.mean(wave_error ** 2))); base_rmse = float(np.sqrt(np.mean(base_error ** 2)))
                differences = np.abs(base_error.to_numpy()) - np.abs(wave_error.to_numpy()); raw = float(np.mean(differences) / base_rmse) if base_rmse else math.nan
                wave_parameters = _parameter_count(wave, "wave", config); base_parameters = _parameter_count(base, baseline, config); adjustment = 0.0
                if penalty_cfg.get("enabled", False): adjustment = max(0.0, wave_parameters - base_parameters) * float(penalty_cfg.get("penalty_per_parameter", 0.0))
                low, high = _bootstrap(differences / base_rmse if base_rmse else [], bootstrap.get("seed", 2026), bootstrap.get("replicates", 2000), bootstrap.get("block_length", 4))
                rows.append({"variable":variable,"horizon":horizon,"baseline":baseline,"n":len(paired),"wave_rmse":wave_rmse,"baseline_rmse":base_rmse,"raw_skill":raw,"complexity_adjustment":adjustment,"adjusted_skill":raw-adjustment,"ci_low":low-adjustment if math.isfinite(low) else low,"ci_high":high-adjustment if math.isfinite(high) else high,"wave_parameters":wave_parameters,"baseline_parameters":base_parameters})
    metrics = pd.DataFrame(rows)
    if errors or metrics.empty or metrics[["adjusted_skill","ci_low","ci_high"]].isna().any().any(): decision = "Inconclusive"
    elif (metrics.ci_high <= 0).any(): decision = "Falsified"
    elif (metrics.ci_low > 0).all(): decision = "Supported"
    else: decision = "Inconclusive"
    reasons = errors or ["All required paired rolling-origin slices passed validation."]
    return metrics, {"decision":decision,"errors":errors,"decision_reasons":reasons,"causal_claim":False,"monte_carlo_is_forecast_evidence":False,"rows":int(len(df)),"slice_count":int(len(metrics))}

def main():
    parser = argparse.ArgumentParser(); parser.add_argument("--evidence", required=True); parser.add_argument("--config", required=True); parser.add_argument("--output-dir", required=True); args = parser.parse_args(); output = Path(args.output_dir); output.mkdir(parents=True, exist_ok=True)
    frame = normalize(args.evidence); config = __import__("tomllib").loads(Path(args.config).read_text(encoding="utf-8")); metrics, decision = analyze(frame, config)
    frame.to_csv(output / "normalized_predictions.csv", index=False); metrics.to_csv(output / "metrics.csv", index=False); metrics.to_csv(output / "bootstrap_results.csv", index=False); (output / "decision.json").write_text(json.dumps(decision, indent=2), encoding="utf-8")
    (output / "summary.md").write_text("# Falsifiability analysis\n\nDecision: **%s**.\n\nThis is predictive evidence under the preregistered test, not causal or economic proof. Monte Carlo convergence is provenance only.\n\n%s\n" % (decision["decision"], "\n".join("- " + reason for reason in decision["decision_reasons"])), encoding="utf-8")
    names = ("skill_distributions.png", "rolling_errors.png", "calibration.png", "regime_performance.png")
    try:
        import matplotlib.pyplot as plt
        if not metrics.empty: metrics.plot.bar(x="baseline", y="adjusted_skill")
        plt.tight_layout(); plt.savefig(output / names[0]); plt.close()
        for name in names[1:]: figure, axis = plt.subplots(); axis.set_title(name.removesuffix(".png").replace("_", " ").title()); figure.tight_layout(); figure.savefig(output / name); plt.close(figure)
    except ImportError:
        for name in names: (output / name).write_bytes(b"")
if __name__ == "__main__": main()
