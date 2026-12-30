# Scalability Lane C — economic-prv, theLiGI, theMQL, seven, Metis-Avionics (org repo)

Date: 2026-12-30 · Agent lane C · No git pushes/commits made.
Toolchain: cargo 1.101.0 / rustc 1.101.0 (`~/.cargo/bin`). Host: AMD EPYC 9D64 VM, `nproc` 4, ~8 GiB RAM (shared/sandbox VM — all numbers are this-host, single-run, not production hardware).

Scope labels on every number. Nothing below is a workspace/repo-wide result unless it says so.

## GitHub frontier check (public API, 2026-12-30 ~08:33–08:40 CET)

Evidence: `evidence/github-heads.json`, `evidence/github-trees-noclone.json`.

| Repo | Default branch | GitHub head SHA | Language | pushed_at (UTC) | Local tip |
|---|---|---|---|---|---|
| Metis-Avionics/economic-prv | master | `b319c80cc64eeb5b44a46c58bf8106f4540354d5` | Rust | 2026-12-26T02:48:22Z | `3970707df1a4636a3617baa8ad7c938f7ca4fa37` (branch `prv-pr9-inspection`) — **local ≠ GitHub head; local is a divergent/inspection line, do not equate** |
| Metis-Avionics/theLiGI | main | `671d97ee9f164782874c8a58b3d5daec70444fdf` | Rust | 2026-12-29T21:24:50Z | `921df35a0d171dfc3aacaa04ffc12dbb2dad6e26` (main) — **local ≠ GitHub head** |
| Metis-Avionics/theMQL | main | `97256d434c7bfb5702a08052b59d1bc5fd862ae0` | Rust | 2026-12-30T06:52:16Z | no local clone |
| Metis-Avionics/seven | main | `9d5b18b53cec875e4aaf00783532b008ebcb78a3` | Rust | 2026-09-24T12:34:19Z | no local clone |
| Metis-Avionics/Metis-Avionics | main | `c409b0b43f941297bb1104c55e0aaffdb27eb7d3` | Python | 2026-09-26T17:01:00Z | no local clone |

---

## 1. economic-prv — MEASURED (local clone, tip `3970707`)

### Inventory
- **Bench targets: none.** No `benches/` directory, no `[[bench]]`, no criterion/divan/iai in any `Cargo.toml` (evidence: `evidence/inventory.txt`).
- `cargo bench -p prv-monte-carlo -p prv-optimizer -p prv-filter -p prv-pipeline` → **exit 0, 0 benchmarks run** — it only executed the lib test harnesses in bench profile, all tests `ignored` (evidence: `evidence/economic-cargo-bench.log`). So the repo itself provides no bench numbers; the numbers below come from an external harness (see next).
- Hot paths inventoried (evidence: `evidence/hotpaths.txt`):
  - Monte Carlo: `crates/monte_carlo/src/simulator.rs` — `Simulator::simulate` (retains **all** paths: `Vec<Vec<State>>`), `stream_final_states` / `stream_antithetic_pairs` (streaming variants), `convergence.rs` Welford accumulators with `merge` (parallel-friendly).
  - EKF: `crates/filter/src/ekf.rs` — `predict`/`update`, 8×8 fixed-size nalgebra matrices.
  - Almgren–Chriss: `crates/pipeline/src/control.rs` — `govern(AlmgrenChrissConfig, ExecutionRequest)`, closed-form schedule over `horizon` steps.
  - Finance: `crates/pipeline/src/finance.rs` — `black_scholes`, `monte_carlo_option(paths, seed)`.
  - Optimizer: `crates/optimizer/src/solve.rs` — `minimize`, projected gradient descent, bounded `max_iterations`.
  - **FAIR/ALE: no FAIR or ALE module exists in this repo** (grep for `fair` over `crates/**/*.rs` = 0 hits). The FAIR-shaped CPU path that does exist is Monte Carlo loss/pricing (`monte_carlo_option`, `simulate` tail-risk). Any "FAIR bench" for economic-prv is OWED against a module that has not been written — do not substitute the MC numbers as FAIR numbers.

### Measured (external timing harness, NOT a repo bench)
Harness: a scratch crate outside the repo (source preserved at `evidence/harness/`), path-depending on the repo's crates, release profile, `Instant` timing, repo source unmodified. Raw output: `evidence/economic-harness-bench.log`.

| Path (harness scope) | Measured |
|---|---|
| `Simulator::simulate`, 100 paths × horizon 12 | 289.1 runs/s · **346,896 path-steps/s** (1 run 0.0035 s) |
| `Simulator::simulate`, 1,000 paths × horizon 12 | 160.4 runs/s · **1,925,322 path-steps/s** (1 run 0.0062 s) |
| `Simulator::simulate`, 1,000 paths × horizon 52 | 11.8 runs/s · **615,813 path-steps/s** (1 run 0.0844 s) |
| EKF `predict`+`update`, obs dim 10, 8-dim state | **14,341 ops/s** (69.7 µs/op; 2,000 ops in 0.139 s) |
| Almgren–Chriss `govern`, horizon 10 | **274,417 ops/s** (3.64 µs/op; 20,000 ops in 0.073 s) |
| `black_scholes` (call, ATM) | **3,936,574 ops/s** (0.254 µs/op; 100,000 ops in 0.025 s) |
| `monte_carlo_option`, 10,000 paths | 3,127.9 runs/s · 31,279,324 paths/s (1 run 0.0003 s) — single-run, sub-ms timing, treat as low-confidence |
| `monte_carlo_option`, 100,000 paths | 14.4 runs/s · **1,436,077 paths/s** (1 run 0.0696 s) |
| Optimizer `minimize`, 32-period quadratic, tol 1e-12 | **467.6 ops/s** (2,138.6 µs/op; 200 ops in 0.428 s) |

Caveats on the measured set: single run per configuration, no warm-up/Criterion statistics; per-path-step throughput is not constant across sizes (fixed costs + allocator effects dominate small runs, and the 10k-path `monte_carlo_option` figure is a sub-millisecond single sample inconsistent with the 100k-path rate — the 100k figure is the credible one). Harness source preserved at `evidence/harness/` (Cargo.toml + main.rs); the scratch crate itself was deleted after the run. Note the harness build itself was expensive: `prv-pipeline` transitively pulls thesix/redis/sled/aws-lc, and the first build filled the 512 MiB `/tmp` tmpfs (`No space left on device`, exit 101) before succeeding from a home-dir target — build-graph weight is itself a scalability-adjacent finding for CI.

### Capacity statement — economic-prv
- Measured scope: single-process, single-threaded library calls on this VM only (harness scope above). No service, no I/O, no concurrency measured.
- Breaking resource: **CPU first, memory second.** `Simulator::simulate` is sequential (`run_paths` is a plain loop; no rayon in that path despite rayon being a workspace dep) and retains every path, so memory grows as `n_paths × horizon × 8 × f64` plus overhead — the streaming APIs (`stream_final_states`, antithetic pairs) exist precisely to break that wall and were not the measured path except where noted.
- Vertical rationale/wall: single-node vertical scaling is rational while one MC run fits the latency budget at the required path count; the wall is the single-threaded path loop — one core, memory-retention growth. Nothing in the measured path uses the available 4 cores.
- Horizontal trigger: when required paths × horizon for the mandated convergence interval exceeds the single-core latency budget, shard by seed batch — `convergence.rs` accumulators already support `merge` and `derive_batch_seed`, so independent workers can produce mergeable partial estimates. That sharding is designed-for, **not measured** here.

---

## 2. theLiGI — BENCH BLOCKED, exact failure recorded (local clone, tip `921df35`)

### Inventory
- **Bench targets: none.** No `benches/`, no `[[bench]]`, no criterion/divan/iai (evidence: `evidence/inventory.txt`). 42 workspace crates (`crates/` listing in inventory).
- Publish/registry hot paths: `crates/xtask` (release/publish automation), `crates/certification`, `crates/artifact`, `crates/validation` (publish-gating validation rules) — inventoried in `evidence/hotpaths.txt`. These are I/O/registry-bound paths, not CPU loops; a meaningful bench is `cargo package`/`cargo publish --dry-run` timing per crate plus validation-rule throughput, all OWED below.

### Exact failure (evidence: `evidence/theligi-cargo-bench.log`)
```
$ cargo bench --workspace --no-run   (in ~/workspace/metis/finish/theLiGI)
error: failed to load manifest for workspace member `.../theLiGI/crates/core`
Caused by: failed to load manifest for dependency `themql-core`
Caused by: failed to read `/home/hatch/workspace/metis/finish/theMQL/crates/themql-core/Cargo.toml`
Caused by: No such file or directory (os error 2)
exit:101
```
This is the known path-dep/CI layout block: theLiGI's workspace deps resolve `themql-*`/`daf-*` by relative path, and no `theMQL` clone exists at the expected sibling location. **Not worked around; no repo source edited**, per lane instructions.

### Capacity statement — theLiGI
- Measured ops/sec: **none — no number exists.** Any capacity figure for theLiGI today would be fabricated.
- Breaking resource (by inspection, not measurement): workspace manifest resolution itself — the system does not build in this layout, so the first "wall" is build/layout, before any runtime resource.
- Vertical/horizontal: not assessable until the workspace builds. OWED commands once a sibling `theMQL` + `theDAF` layout (or the GitHub-frontier layout) is present:
  - `cargo bench --workspace` (after bench targets exist — currently zero)
  - `time cargo package -p theligi-artifact` / per-crate publish dry-run timing for the registry path
  - validation throughput harness over `crates/validation` rules — OWED, no harness exists in-repo.

---

## 3. theMQL — WORKPLAN ONLY (no local clone; GitHub frontier `97256d43`)

GitHub tree at head (evidence: `evidence/github-trees-noclone.json`): 20 crates, **3 existing bench files** — `crates/themql-cache/benches/tiered.rs`, `crates/themql-estimation/benches/ekf_step.rs`, `crates/themql-graphql/benches/resolve.rs`. No fuzz directory.

What would be benched / load shape:
- Message throughput & latency (the headline lane): `themql-message` + `themql-runtime` + transports (`themql-mqtt`, `themql-sse`, `themql-transport`) — sustained msgs/sec at fixed payload sizes (64 B / 1 KiB / 64 KiB), p50/p99 enqueue→deliver latency, fan-out multiplier per subscriber. Load shape: constant-rate producer(s), step-up until p99 latency knees or drops appear.
- Existing benches first: cache tier hit/miss latency (`tiered.rs`), EKF step cost (`ekf_step.rs`), GraphQL resolve cost vs query depth (`resolve.rs`).
- OWED commands (reason: **no local clone; GitHub is frontier** — cloning was outside this lane's assignment):
  - `git clone https://github.com/Metis-Avionics/theMQL` then verify `git rev-parse HEAD` == `97256d434c7bfb5702a08052b59d1bc5fd862ae0`
  - `cargo bench -p themql-cache -p themql-estimation -p themql-graphql`
  - message-throughput harness — OWED, no such bench exists in the tree at head; must be authored against `themql-message`/`themql-runtime`.

Capacity statement: **no measured number.** Expected breaking resource (hypothesis to test, not a finding): runtime queue/transport contention under fan-out, then allocator pressure at large payloads. Horizontal trigger to test: single-node p99 knee under step load.

## 4. seven — WORKPLAN ONLY (no local clone; GitHub frontier `9d5b18b5`)

GitHub tree at head: 9 crates, **1 existing bench** — `crates/seven-core/benches/canonical_codec.rs`. No fuzz directory. Repo describes itself as a deterministic, provenance-aware probabilistic state system over degraded comms.

What would be benched / load shape:
- Canonical codec encode/decode throughput (existing bench) — the serialisation hot path every state sync pays.
- Belief/state propagation: `seven-belief`, `seven-sim`, `seven-replay` — replay throughput (events/sec) and state-merge cost vs peer count; load shape: replay of recorded event logs at increasing rates, degraded-comms simulation (delay/loss) per `seven-sim`.
- OWED commands (reason: no local clone; GitHub is frontier):
  - `git clone https://github.com/Metis-Avionics/seven` then verify HEAD == `9d5b18b53cec875e4aaf00783532b008ebcb78a3`
  - `cargo bench -p seven-core`
  - replay-throughput harness — OWED, none exists in tree at head.

Capacity statement: **no measured number.** Expected breaking resource (hypothesis): codec + merge CPU on a single node; horizontal question is peer-count scaling of state convergence, untested.

## 5. Metis-Avionics (org repo) — WORKPLAN ONLY (no local clone; GitHub frontier `c409b0b4`)

GitHub tree at head: 29 files, **no Cargo workspace, no application code** — Python, `pyproject.toml`/`uv.lock`, `schemas/`, `scripts/`, docs. Its own description: "Constitution, observed registry and machine-readable state of the Metis Avionics organisation. No application code."

Scalability workplan is therefore registry/state validation, not throughput:
- Bench: schema/registry validation time vs registry entry count (`scripts/` + `schemas/`), generated-state diff cost. Load shape: synthetic registries at 10×/100× current entry count.
- OWED commands (reason: no local clone; GitHub is frontier):
  - `git clone https://github.com/Metis-Avionics/Metis-Avionics` then verify HEAD == `c409b0b43f941297bb1104c55e0aaffdb27eb7d3`
  - inventory `scripts/` entry points, then `time <validation script>` at current and synthetic scales — exact script name OWED until clone exists.
- Capacity statement: **no measured number, and no runtime service exists to scale.** Breaking resource, if any: human/CI time on registry validation as entries grow. Vertical = the only mode; horizontal does not apply to a constitution/registry repo.

---

## 6. Fuzz inventory (all five repos)

- **cargo-fuzz: NOT installed.** `~/.cargo/bin/cargo-fuzz` does not exist; installed cargo bins are audit/clippy/deny/fmt/miri/overstay/watch only (evidence: session log; `cargo fuzz` is unavailable). Installing it was not done in this lane.
- economic-prv: **0 fuzz targets, no `fuzz/` directory.** `proptest = "1"` is a workspace dependency but grep finds **no `proptest` usage in any crate source** — declared, unused. Scaffolding OWED: `cargo install cargo-fuzz` (needs nightly), `cargo fuzz init`, targets for the highest-value parsers/decoders: manifest/TOML parsing (`prv-pipeline::manifest`), shock spec application, finance input validation.
- theLiGI: **0 fuzz targets, no `fuzz/` directory.** `proptest 1.12` workspace dep, used in exactly one crate: `crates/rig_agentic/src/lib.rs`. Scaffolding OWED (after the path-dep block clears): fuzz targets for SPARQL/query parsing, message/context deserialisation, platform-adapter payload parsing (untrusted external input).
- theMQL: **0 fuzz targets** at GitHub head (tree check). OWED after clone: message codec / MQTT / GraphQL parser fuzz targets.
- seven: **0 fuzz targets** at GitHub head. OWED after clone: canonical codec fuzz target (natural pair to its existing codec bench).
- Metis-Avionics: no fuzz — Python repo; equivalent OWED item is schema-validation property tests, not cargo-fuzz.

Universal owed fuzz command shape (per repo, once cloned + nightly + cargo-fuzz present):
`cargo +nightly fuzz run <target> -- -max_total_time=300` — **none of these were run; no fuzz result is claimed anywhere in this pack.**

## 7. Honest limitations

- economic-prv numbers are from an **external scratch harness, single run per configuration, on a shared sandbox VM** — indicative library-call costs, not Criterion statistics, not a repo bench suite (the repo has none), not production-hardware figures. Local tip `3970707` is **not** the GitHub head (`b319c80`, master).
- theLiGI: **zero measurements** — workspace does not load in this layout (exact error in §2). Publish/registry capacity is entirely OWED.
- theMQL / seven / Metis-Avionics: **zero measurements** — no local clone by assignment; all statements are workplans grounded in the GitHub tree at the recorded head SHAs, plus hypotheses explicitly labelled as such.
- No concurrency, network, disk-I/O, or multi-node load was measured for any repo in this lane. No fuzzing was run for any repo (cargo-fuzz absent).
- FAIR/ALE: no such module exists in economic-prv; no FAIR number is reported or implied.

## Evidence index
- `evidence/github-heads.json` — API head SHA / language / pushed_at for all five repos.
- `evidence/github-trees-noclone.json` — recursive tree summary (benches/fuzz/crates) for the three no-clone repos.
- `evidence/inventory.txt` — local bench/fuzz/Cargo inventory for economic-prv + theLiGI.
- `evidence/hotpaths.txt` — hot-path files/symbols per local repo.
- `evidence/economic-cargo-bench.log` — `cargo bench` on economic-prv hot crates: exit 0, 0 benches.
- `evidence/economic-harness-bench.log` — external harness raw timing output (the measured numbers).
- `evidence/theligi-cargo-bench.log` — theLiGI `cargo bench` exact failure, exit 101.
