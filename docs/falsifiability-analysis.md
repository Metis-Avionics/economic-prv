# Falsifiability analysis

Run the reusable analysis with:

```text
python scripts/analyze_falsifiability.py --evidence <evidence.json|predictions.csv> --config specs/falsifiability.toml --output-dir <directory>
```

CSV input is long form with `timestamp`, `split`, `observed`, `forecast`, `model`,
`horizon`, `variable`, and `leakage_status`. JSON may contain a `predictions`,
`rows`, or `records` array; the committed legacy walk-forward JSON is also
normalized as wave predictions. Real historical runs must provide the four
classical baselines configured in `specs/falsifiability.toml`; this requirement
and the decision policy do not change when new data are added.

The result is predictive support only under the preregistered rolling-origin
test. It is not causal evidence or proof of literal quantum economics. Monte
Carlo convergence artifacts are provenance and cannot substitute for held-out
forecast evidence.
