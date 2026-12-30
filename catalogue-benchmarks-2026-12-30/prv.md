# daf-prv / economic-prv — Monte Carlo, regime stress, optimisation

Scope: catalogue-bench harness, this session, two runs, sandbox VM.
Shim-vs-direct pair = `daf_prv::regime_stress` vs the identical
Simulator reduction hand-written on `prv-monte-carlo` (the "glued"
equivalent a caller would write without the shim).

## Shim overhead — the catalogue's central claim, this shim

| Operation (64 paths × 12 steps) | Run 1 | Run 2 |
|---|---|---|
| SHIM `daf_prv::regime_stress` | 50.7 µs/call | 38.8 µs/call |
| DIRECT Simulator loop, same reduction | 61.5 µs/call | 41.5 µs/call |

**Verdict: no shim overhead detected.** The shim is at or below the
direct loop in both runs; the difference is run-to-run variance on a
contended host. Per path-step at this shape: ~55–66 ns (shim),
i.e. ~15M path-steps/s for short-horizon per-path-seeded simulation.

## Cited prv numbers (scalability pack lane C, external harness, single-run, this VM class)

| Operation | Measured |
|---|---|
| MC simulate (full path retention) | 1.93M path-steps/s (1,000×12); 616k/s (1,000×52) |
| MC pricer | 1.44M paths/s |
| EKF predict+update (prv-filter) | 14,341 ops/s |
| Almgren-Chriss govern | 274,417 ops/s |
| Black-Scholes | 3.94M ops/s |
| Optimizer minimize (32 periods) | 467.6 ops/s |

The two MC shapes are different code paths (per-path seeded shock
simulation vs retained-path simulate) — the per-step rates differ
~8× and neither substitutes for the other; both are labelled with
their shape above.

## FAIR / ALE

economic-prv contains **no FAIR/ALE module** (grep-verified in the
scalability pack; still true). FAIR ALE evaluation cost lives in
mitred-quantify and is measured in `segments/mitred.md`:
`run_monte_carlo` at 1M runs = 0.68–0.79 s in this harness.
Any "prv FAIR bench" is OWED against a module that has not been
written — not substituted.

## Single-threaded baseline

All prv numbers above and in lane C are single-threaded path loops.
The Rayon-parallel comparison for the prv-shaped MC exists in the
mitred segment (1M-path escalation, jobs=2 ≈1.67M paths/s cited) —
prv's own `simulate` has no parallel variant to bench; authoring one
is OWED, command: external harness with `rayon` over seed batches in
`~/workspace/metis/economic-prv`, `cargo run --release -p <harness>`.
