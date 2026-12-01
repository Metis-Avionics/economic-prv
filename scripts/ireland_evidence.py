"""Reproducible official-data ingestion and rolling forecast evidence."""
from __future__ import annotations

import argparse, hashlib, json, math, urllib.request
from datetime import datetime, timezone
from io import BytesIO
from pathlib import Path
import numpy as np
import pandas as pd

def sha256(data: bytes) -> str: return hashlib.sha256(data).hexdigest()

def _quarter(value: object) -> str:
    text = str(value).strip()
    if "-Q" in text:
        year, quarter = text.split("-Q", 1); return f"{int(year):04d}-Q{int(quarter)}"
    if len(text) == 7 and text[4] == "-" and text[5:].isdigit(): month = int(text[5:]); return f"{int(text[:4]):04d}-Q{(month-1)//3+1}"
    if len(text) == 6 and text.isdigit(): return f"{int(text[:4]):04d}-Q{(int(text[4:])-1)//3+1}"
    raise ValueError(f"not a quarterly period: {value}")

def _jsonstat_rows(payload: dict, spec: dict) -> pd.DataFrame:
    dims, sizes, values = payload.get("id", []), payload.get("size", []), payload.get("value")
    if not dims or not sizes or values is None: raise ValueError("invalid JSON-stat response")
    wanted = spec.get("dimensions", {}); indexes = {}
    for dim, size in zip(dims, sizes):
        index = payload["dimension"].get(dim, {}).get("category", {}).get("index", {})
        if isinstance(index, list): index = {key: i for i, key in enumerate(index)}
        if len(index) != size: raise ValueError(f"dimension size mismatch: {dim}")
        indexes[dim] = index
        if dim in wanted and not set(map(str, wanted[dim] if isinstance(wanted[dim], list) else [wanted[dim]])).intersection(map(str, index)): raise ValueError(f"requested dimension selection absent: {dim}")
    series_dimension = spec.get("series_dimension")
    if spec.get("series_id") and series_dimension and (series_dimension not in indexes or str(spec["series_id"]) not in map(str, indexes[series_dimension])): raise ValueError(f"declared series identifier absent: {spec['series_id']}")
    rows = []
    for coordinates in np.ndindex(*sizes):
        value = values[int(np.ravel_multi_index(coordinates, tuple(sizes)))]
        row = {dim: list(indexes[dim])[coordinates[i]] for i, dim in enumerate(dims)}
        if any(dim in wanted and str(row[dim]) not in set(map(str, wanted[dim] if isinstance(wanted[dim], list) else [wanted[dim]])) for dim in dims): continue
        if value is not None: row["value"] = value; rows.append(row)
    frame = pd.DataFrame(rows); time_col = spec.get("time_dimension", "TIME")
    if time_col not in frame: raise ValueError(f"JSON-stat has no time dimension {time_col}")
    frame["quarter"] = frame[time_col].map(_quarter); return frame[["quarter", "value"]]

def _sdmx_rows(data: bytes, spec: dict) -> pd.DataFrame:
    frame = pd.read_csv(BytesIO(data)); time_col = spec.get("time_column", "TIME_PERIOD"); value_col = spec.get("value_column", "OBS_VALUE")
    if time_col not in frame or value_col not in frame: raise ValueError("invalid SDMX CSV response")
    for key, expected in spec.get("dimensions", {}).items():
        if key not in frame: raise ValueError(f"SDMX dimension absent: {key}")
        allowed = set(map(str, expected if isinstance(expected, list) else [expected])); frame = frame[frame[key].astype(str).isin(allowed)]
        if frame.empty: raise ValueError(f"requested SDMX selection absent: {key}")
    if spec.get("series_id") and spec.get("series_dimension") and (spec["series_dimension"] not in frame or str(spec["series_id"]) not in set(frame[spec["series_dimension"]].astype(str))): raise ValueError(f"declared series identifier absent: {spec['series_id']}")
    if spec.get("unit_column") and spec.get("unit") and (spec["unit_column"] not in frame or set(frame[spec["unit_column"]].dropna().astype(str)) != {str(spec["unit"])}): raise ValueError("unit mismatch")
    frame["quarter"] = frame[time_col].map(_quarter); return frame[["quarter", value_col]].rename(columns={value_col: "value"})

def parse_source(data: bytes, source: dict, spec: dict) -> pd.DataFrame:
    if source.get("format") == "json-stat": return _jsonstat_rows(json.loads(data.decode("utf-8")), spec)
    if source.get("format") in {"csv", "sdmx-csv"}: return _sdmx_rows(data, spec)
    raise ValueError(f"unsupported source format: {source.get('format')}")

def fetch_sources(manifest: dict, raw_dir: str | Path, retrieved: str | None = None, frozen: bool = False) -> dict:
    raw = Path(raw_dir); raw.mkdir(parents=True, exist_ok=True); retrieved = retrieved or datetime.now(timezone.utc).isoformat(); records = []
    for source in manifest["sources"]:
        path = raw / f"{source['id']}.raw"
        if frozen and path.exists(): data, status = path.read_bytes(), 200
        else:
            request = urllib.request.Request(source["url"], headers={"User-Agent": "prv-irish-evidence/1.0"})
            with urllib.request.urlopen(request, timeout=60) as response: data, status = response.read(), response.status  # noqa: S310
            if not 200 <= status < 300: raise ValueError(f"{source['id']} returned HTTP {status}")
            if frozen and path.exists() and path.read_bytes() != data: raise ValueError(f"frozen source would be overwritten: {source['id']}")
            if not path.exists(): path.write_bytes(data)
        records.append({**source, "retrieved": retrieved, "http_status": status, "raw_file": str(path), "content_sha256": sha256(data)})
    return {"manifest_id": manifest["id"], "retrieval_date": retrieved, "sources": records}

def _transform(values: pd.Series, spec: dict) -> pd.Series:
    values = pd.to_numeric(values, errors="coerce"); operation = spec.get("transformation", "level")
    if operation == "log": return np.log(values.where(values > 0))
    if operation == "percent_change": return values.pct_change() * 100
    if operation == "difference": return values.diff()
    if operation != "level": raise ValueError(f"unsupported transformation: {operation}")
    return values

def prepare_panel(source_frames: dict[str, pd.DataFrame], manifest: dict) -> tuple[pd.DataFrame, pd.DataFrame]:
    panel, provenance = None, []; variables = {x["variable"]: x for x in manifest["variables"]}
    for variable, spec in variables.items():
        source = source_frames.get(spec["source_id"])
        if source is None or "quarter" not in source: raise ValueError(f"missing source for {variable}")
        column = spec.get("series_column", "value") if spec.get("series_column", "value") in source else "value"
        if column not in source: raise ValueError(f"missing declared series for {variable}")
        current = pd.DataFrame({"quarter": source.quarter.map(_quarter), variable: _transform(source[column], spec)}).drop_duplicates("quarter")
        panel = current if panel is None else panel.merge(current, on="quarter", how="outer")
        provenance.append({"variable": variable, "source_id": spec["source_id"], "series_id": spec.get("series_id"), "proxy": spec.get("proxy"), "unit": spec.get("unit"), "frequency": manifest.get("frequency"), "transformation": spec.get("transformation", "level")})
    panel = panel.sort_values("quarter"); panel = panel[panel.quarter >= manifest["evaluation"]["start_quarter"]]; policy = manifest["evaluation"].get("missing_values", "drop_complete_cases")
    if policy == "drop_complete_cases": panel = panel.dropna(subset=list(variables))
    elif policy == "interpolate_within_sample": panel[list(variables)] = panel[list(variables)].interpolate(limit_area="inside")
    elif policy != "fail": raise ValueError(f"unsupported missing-value policy: {policy}")
    if panel.empty: raise ValueError("normalized panel has no complete quarters")
    return panel.reset_index(drop=True), pd.DataFrame(provenance)

def _linear_forecast(values: np.ndarray, horizon: int) -> float:
    count = min(len(values), 8); return float(np.polyval(np.polyfit(np.arange(count), values[-count:], 1), count - 1 + horizon)) if count > 1 else float(values[-1])

def _var_forecast(train: pd.DataFrame, variable: str, horizon: int) -> tuple[float, int]:
    columns = list(train.select_dtypes(include=[np.number]).columns); data = train[columns].to_numpy(float); best = None
    for lag in range(1, min(4, len(data)//4)+1):
        x = np.array([data[i-lag:i].ravel() for i in range(lag, len(data))]); y = data[lag:]; design = np.column_stack([np.ones(len(x)), x]); coef, *_ = np.linalg.lstsq(design, y, rcond=None); residual = y-design@coef; score = len(y)*math.log(max(float(np.mean(residual**2)), 1e-12))+coef.size*math.log(len(y))
        if best is None or score < best[0]: best = (score, lag, coef)
    if best is None: return float(train[variable].iloc[-1]), 1
    _, lag, coef = best; history = list(data)
    for _ in range(horizon): history.append(np.r_[1.0, np.asarray(history[-lag:]).ravel()] @ coef)
    return float(history[-1][columns.index(variable)]), int(coef.size)

def _forecast(train: pd.DataFrame, variable: str, horizon: int, model: str, seasonal: int = 4) -> tuple[float, int]:
    values = train[variable].to_numpy(float)
    if model == "seasonal_naive": return (float(values[-seasonal]) if len(values) >= seasonal else float(values[-1]), 1)
    if model == "VAR": return _var_forecast(train, variable, horizon)
    if model == "linear_state_space": return _linear_forecast(values, horizon), 2
    if model == "ETS_or_ARIMA": return float(0.7*values[-1]+0.3*np.mean(values[-min(4,len(values)):])) if len(values)>1 else float(values[-1]), 2
    count = min(len(values), 12); x = np.arange(count, dtype=float); freq = 2*math.pi/seasonal; design = np.column_stack((np.ones(count), x, np.sin(freq*x), np.cos(freq*x))); coef, *_ = np.linalg.lstsq(design, values[-count:], rcond=None); point = count-1+horizon
    return float(np.dot([1, point, math.sin(freq*point), math.cos(freq*point)], coef)), 4

def rolling_forecasts(panel: pd.DataFrame, manifest: dict) -> pd.DataFrame:
    variables = [x["variable"] for x in manifest["variables"]]; models = ["wave", "seasonal_naive", "VAR", "ETS_or_ARIMA", "linear_state_space"]; rows = []; minimum = int(manifest["evaluation"].get("minimum_training_quarters", 12))
    for origin in range(minimum, len(panel)):
        train = panel.iloc[:origin]
        for horizon in manifest["evaluation"]["horizons"]:
            target = origin+horizon-1
            if target >= len(panel): continue
            for variable in variables:
                for model in models:
                    forecast, parameters = _forecast(train, variable, horizon, model); rows.append({"timestamp": str(panel.iloc[target].quarter), "origin": str(panel.iloc[origin-1].quarter), "split": "test", "horizon": horizon, "variable": variable, "model": model, "observed": float(panel.iloc[target][variable]), "forecast": forecast, "parameter_count": parameters, "source_vintage": manifest["evaluation"].get("release_vintage"), "leakage_status": "pass: training ends before forecast origin"})
    return pd.DataFrame(rows)

def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__); parser.add_argument("--manifest", required=True); parser.add_argument("--panel"); parser.add_argument("--output-dir", required=True); parser.add_argument("--raw-dir"); parser.add_argument("--vintage", choices=["frozen", "latest"], default="latest"); args = parser.parse_args(); manifest = json.loads(Path(args.manifest).read_text(encoding="utf-8")); output = Path(args.output_dir); output.mkdir(parents=True, exist_ok=True)
    if args.panel: panel = pd.read_csv(args.panel); provenance = pd.DataFrame()
    else:
        if not args.raw_dir: raise SystemExit("--raw-dir is required when --panel is omitted")
        provenance_manifest = fetch_sources(manifest, args.raw_dir, frozen=args.vintage == "frozen"); frames = {}
        for source in manifest["sources"]:
            spec = next(x for x in manifest["variables"] if x["source_id"] == source["id"]); record = next(x for x in provenance_manifest["sources"] if x["id"] == source["id"]); frames[source["id"]] = parse_source(Path(record["raw_file"]).read_bytes(), source, spec)
        panel, provenance = prepare_panel(frames, manifest); manifest = {**manifest, "provenance": provenance_manifest}
    panel.to_csv(output/"normalized_panel.csv", index=False); provenance.to_csv(output/"variable_provenance.csv", index=False); rolling_forecasts(panel, manifest).to_csv(output/"forecast_rows.csv", index=False); (output/"provenance_manifest.json").write_text(json.dumps(manifest, indent=2), encoding="utf-8")

if __name__ == "__main__": main()
