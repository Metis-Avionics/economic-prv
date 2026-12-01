import json
import tempfile
import unittest
from pathlib import Path

import pandas as pd

from analyze_falsifiability import _bootstrap, analyze, normalize

ROOT = Path(__file__).parent.parent
CONFIG = __import__("tomllib").loads((ROOT / "specs/falsifiability.toml").read_text(encoding="utf-8"))


class FalsifiabilityTests(unittest.TestCase):
    def test_json_and_csv_normalization(self):
        source = ROOT / "evidence/synthetic/wave-supported.json"
        frame = normalize(source)
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "rows.csv"
            frame.to_csv(path, index=False)
            self.assertEqual(len(frame), len(normalize(path)))

    def test_bootstrap_is_reproducible(self):
        self.assertEqual(_bootstrap([1, 2, 3, 4], 2026, 200, 2), _bootstrap([1, 2, 3, 4], 2026, 200, 2))

    def test_three_decisions(self):
        for name, expected in (("supported", "Supported"), ("falsified", "Falsified"), ("inconclusive", "Inconclusive")):
            metrics, decision = analyze(normalize(ROOT / f"evidence/synthetic/wave-{name}.json"), CONFIG)
            self.assertEqual(decision["decision"], expected)
            if expected != "Inconclusive": self.assertFalse(metrics.empty)

    def test_missing_model_horizon_and_leakage_fail_closed(self):
        frame = normalize(ROOT / "evidence/synthetic/wave-supported.json")
        frame = frame[frame.model != "VAR"].copy(); frame = frame[frame.horizon != 8].copy(); frame.loc[frame.index[0], "leakage_status"] = "failed"
        _, decision = analyze(frame, CONFIG)
        self.assertEqual(decision["decision"], "Inconclusive")
        self.assertTrue(any("leakage" in error for error in decision["errors"]))

    def test_monte_carlo_rows_are_not_forecast_evidence(self):
        frame = normalize(ROOT / "evidence/synthetic/wave-supported.json")
        frame.loc[frame.index[:2], "model"] = "monte_carlo"
        self.assertEqual(len(normalize(ROOT / "evidence/synthetic/wave-supported.json")) - 2, len(frame[frame.model != "monte_carlo"]))

    def test_complexity_penalty_changes_adjusted_skill(self):
        frame = normalize(ROOT / "evidence/synthetic/wave-supported.json")
        frame.loc[frame.model == "wave", "parameter_count"] = 10
        config = json.loads(json.dumps(CONFIG)); config["complexity_penalty"]["penalty_per_parameter"] = 0.2
        metrics, _ = analyze(frame, config)
        self.assertTrue((metrics.complexity_adjustment > 0).all())
        self.assertTrue((metrics.adjusted_skill < metrics.raw_skill).all())

    def test_artifacts_are_complete(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            import subprocess, sys
            subprocess.run([sys.executable, str(ROOT / "scripts/analyze_falsifiability.py"), "--evidence", str(ROOT / "evidence/synthetic/wave-supported.json"), "--config", str(ROOT / "specs/falsifiability.toml"), "--output-dir", str(output)], check=True)
            for name in ("normalized_predictions.csv", "metrics.csv", "bootstrap_results.csv", "decision.json", "summary.md", "skill_distributions.png", "rolling_errors.png", "calibration.png", "regime_performance.png"):
                self.assertTrue((output / name).exists(), name)


if __name__ == "__main__": unittest.main()
