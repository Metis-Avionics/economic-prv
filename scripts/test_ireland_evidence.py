import unittest

import pandas as pd

from ireland_evidence import prepare_panel, rolling_forecasts


class IrelandEvidenceTests(unittest.TestCase):
    def setUp(self):
        self.manifest = {
            "variables": [
                {"variable": "employment", "source_id": "s", "series_id": "x", "series_column": "employment", "unit": "n"},
                {"variable": "output", "source_id": "s", "series_id": "y", "series_column": "output", "unit": "n", "transformation": "difference"},
            ],
            "evaluation": {"start_quarter": "2000-Q1", "horizons": [1, 4, 8], "minimum_training_quarters": 12}
        }

    def test_normalization_and_transformation(self):
        source = pd.DataFrame({"quarter": ["2000-Q1", "2000-Q2", "2000-Q3"], "employment": [1, 2, 3], "output": [10, 12, 15]})
        panel, provenance = prepare_panel({"s": source}, self.manifest)
        self.assertEqual(list(panel.columns), ["quarter", "employment", "output"])
        self.assertEqual(panel.output.tolist(), [2.0, 3.0])
        self.assertEqual(len(provenance), 2)

    def test_forecasts_are_paired_and_leakage_marked(self):
        quarters = [f"{year}-Q{quarter}" for year in range(2000, 2006) for quarter in range(1, 5)]
        panel = pd.DataFrame({"quarter": quarters, "employment": range(24), "output": range(100, 124)})
        rows = rolling_forecasts(panel, self.manifest)
        self.assertEqual(set(rows.model), {"wave", "seasonal_naive", "VAR", "ETS_or_ARIMA", "linear_state_space"})
        self.assertEqual(set(rows.horizon), {1, 4, 8})
        self.assertTrue(rows.leakage_status.str.startswith("pass").all())
        for row in rows.itertuples():
            self.assertLess(row.origin, row.timestamp)


if __name__ == "__main__": unittest.main()
