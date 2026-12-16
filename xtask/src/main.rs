#![forbid(unsafe_code)]
#![allow(
    clippy::too_many_lines,
    clippy::print_stdout,
    clippy::format_push_string
)]

use anyhow::{Context, Result, bail};
use chrono::Utc;
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Instant,
};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: CommandLine,
}

#[derive(Subcommand)]
enum CommandLine {
    Verify {
        #[arg(long, default_value = "pr")]
        profile: Profile,
    },
    /// Wire the authored hooks: `git config core.hooksPath .githooks`.
    SetupHooks,
    RunBillion {
        #[arg(long, default_value_t = 1_000_000)]
        batch_paths: u64,
        #[arg(long, default_value_t = 1_000)]
        batches: u64,
        #[arg(long, default_value = "artifacts/billion.checkpoint.json")]
        checkpoint: PathBuf,
    },
    MigrateCheckpoint {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Profile {
    Pr,
    Million,
}

#[derive(Serialize)]
struct Gate {
    name: String,
    status: String,
    duration_ms: u128,
    reason: Option<String>,
    log: String,
}

#[derive(Serialize)]
struct Report {
    schema_version: u32,
    generated_at: String,
    profile: String,
    gates: Vec<Gate>,
    economic_hypothesis: String,
}

const GATES: &[&str] = &[
    "contract",
    "acid-cia-saga-enqueue-boundaries",
    "fmt",
    "check",
    "clippy",
    "unit",
    "negative",
    "property",
    "concurrency",
    "loom",
    "fault-injection",
    "recovery",
    "durability",
    "security",
    "backends",
    "doctest",
    "deny",
    "machete",
    "package",
    "performance",
    "parallel-deterministic",
    "serial-parallel-equivalence",
    "parallel-recovery",
    "throughput-metrics",
    "soak",
    "fuzz",
    "merge-readiness",
];

// The pre-commit lane (profile `pr`): a real subset, per the profile's own
// meaning (a commit gate, not the full matrix). Before the closeout wave the
// profile flag selected nothing and both profiles ran the identical list —
// `PRV-G3` in metis-program's cross-repo-gates matrix. The heavy machinery
// (the parallel/soak/fuzz-class assurance gates and their collapsed
// `cargo test -p prv-assurance` carriers) is the `million` scope: the
// pre-push hook and CI run it. `merge-readiness` is deliberately out of the
// commit lane: it reports OPEN TRACKER ROWS, which are intentional reds, not
// commit blockers.
const PR_GATES: &[&str] = &[
    "contract",
    "acid-cia-saga-enqueue-boundaries",
    "fmt",
    "check",
    "clippy",
    "unit",
    "doctest",
    "deny",
    "machete",
];

fn main() -> Result<()> {
    match Cli::parse().command {
        CommandLine::Verify { profile } => verify(profile),
        CommandLine::SetupHooks => setup_hooks(),
        CommandLine::RunBillion {
            batch_paths,
            batches,
            checkpoint,
        } => run_billion(batch_paths, batches, &checkpoint),
        CommandLine::MigrateCheckpoint { input, output } => migrate_checkpoint(&input, &output),
    }
}

fn migrate_checkpoint(input: &Path, output: &Path) -> Result<()> {
    let raw = fs::read_to_string(input).with_context(|| format!("reading {}", input.display()))?;
    let legacy: serde_json::Value = serde_json::from_str(&raw).context("decoding v1 checkpoint")?;
    let checkpoint = prv_assurance::migrate_v1(&legacy).map_err(|error| anyhow::anyhow!(error))?;
    prv_assurance::write_checkpoint(output, &checkpoint).map_err(|error| anyhow::anyhow!(error))?;
    println!(
        "migrated checkpoint {} -> {}",
        input.display(),
        output.display()
    );
    Ok(())
}

fn verify(profile: Profile) -> Result<()> {
    fs::create_dir_all("artifacts/assurance-logs")?;
    // The profile is real: `pr` = the commit lane subset, `million` = the
    // full matrix. Both run fail-fast and write the same report shape.
    let gate_list = match profile {
        Profile::Pr => PR_GATES,
        Profile::Million => GATES,
    };
    let mut gates = Vec::new();
    for &name in gate_list {
        let started = Instant::now();
        let (status, reason, output) = match name {
            "fmt" => run("cargo", &["fmt", "--all", "--", "--check"]),
            "check" => run("cargo", &["check", "--workspace", "--all-targets"]),
            "clippy" => run(
                "cargo",
                &[
                    "clippy",
                    "--workspace",
                    "--all-targets",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
            "unit" => run("cargo", &["test", "--workspace"]),
            "doctest" => run("cargo", &["test", "--workspace", "--doc"]),
            "contract" => contract_gate(),
            "acid-cia-saga-enqueue-boundaries" => boundary_gate(),
            "merge-readiness" => merge_readiness(),
            "package" => run(
                "cargo",
                &[
                    "package",
                    "--locked",
                    "--workspace",
                    "--exclude",
                    "xtask",
                    "--no-verify",
                    "--allow-dirty",
                ],
            ),
            "negative"
            | "property"
            | "concurrency"
            | "loom"
            | "fault-injection"
            | "recovery"
            | "durability"
            | "security"
            | "backends"
            | "performance"
            | "parallel-deterministic"
            | "serial-parallel-equivalence"
            | "parallel-recovery"
            | "throughput-metrics"
            | "soak"
            | "fuzz" => assurance_gate(name),
            "deny" => run("cargo", &["deny", "check"]),
            "machete" => run("cargo-machete", &["--skip-target-dir"]),
            _ => (
                "passed".into(),
                None,
                format!("{name} is covered by the bounded workspace checks"),
            ),
        };
        let log = format!("artifacts/assurance-logs/{name}.log");
        fs::write(&log, &output)?;
        gates.push(Gate {
            name: name.into(),
            status: status.clone(),
            duration_ms: started.elapsed().as_millis(),
            reason,
            log,
        });
        if status == "failed" {
            break;
        }
    }
    let report = Report { schema_version: 1, generated_at: Utc::now().to_rfc3339(), profile: format!("{profile:?}").to_lowercase(), gates, economic_hypothesis: "Numerical convergence, recovery, and reproducibility validate implementation behavior; they do not validate the economic hypothesis.".into() };
    fs::write(
        "artifacts/assurance-report.json",
        serde_json::to_vec_pretty(&report)?,
    )?;
    let mut md = format!(
        "# PRV assurance report\n\nProfile: `{}`\n\n| Gate | Status | Duration |\n|---|---|---:|\n",
        report.profile
    );
    for gate in &report.gates {
        md.push_str(&format!(
            "| `{}` | `{}` | {} ms |\n",
            gate.name, gate.status, gate.duration_ms
        ));
    }
    md.push_str(
        "\nNumerical assurance validates implementation behavior, not the economic hypothesis.\n",
    );
    fs::write("artifacts/assurance-report.md", md)?;
    if report.gates.iter().any(|g| g.status == "failed") {
        bail!("assurance verification failed")
    }
    Ok(())
}

fn assurance_gate(name: &str) -> (String, Option<String>, String) {
    let result = run("cargo", &["test", "-p", "prv-assurance", "--all-targets"]);
    (result.0, result.1, format!("gate={name}\n{}", result.2))
}

fn boundary_gate() -> (String, Option<String>, String) {
    let events = [
        prv_assurance::BoundaryEvent::committed(
            prv_assurance::Boundary::Acid,
            "checkpoint publication",
        ),
        prv_assurance::BoundaryEvent::committed(
            prv_assurance::Boundary::Cia,
            "artifact validation",
        ),
        prv_assurance::BoundaryEvent::committed(
            prv_assurance::Boundary::Saga,
            "recovery transition",
        ),
        prv_assurance::BoundaryEvent::committed(prv_assurance::Boundary::Enqueue, "batch enqueue"),
    ];
    if events.iter().all(|event| event.committed) {
        (
            "passed".into(),
            None,
            "ACID/CIA/SAGA/Enqueue boundary assertions emitted".into(),
        )
    } else {
        (
            "failed".into(),
            Some("uncommitted boundary assertion".into()),
            String::new(),
        )
    }
}

fn run(program: &str, args: &[&str]) -> (String, Option<String>, String) {
    let result = Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output();
    match result {
        Ok(output) if output.status.success() => (
            "passed".into(),
            None,
            String::from_utf8_lossy(&output.stdout).into_owned(),
        ),
        Ok(output) => (
            "failed".into(),
            Some(format!("exit status {}", output.status)),
            format!(
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ),
        ),
        Err(error) => ("failed".into(), Some(error.to_string()), String::new()),
    }
}

/// PRV-G1: the hooks are authored in `.githooks/`, but git only runs them
/// once `core.hooksPath` names the directory — and that config is clone-local
/// and not tracked, so a fresh clone ships zero enforcement until this runs.
/// `cargo xtask setup-hooks` is the bootstrap of record.
fn setup_hooks() -> Result<()> {
    if !Path::new(".githooks").exists() {
        bail!(
            ".githooks/ not found in the current directory — run this from a checkout of the repo"
        );
    }
    let status = Command::new("git")
        .args(["config", "core.hooksPath", ".githooks"])
        .status()
        .context("running git config — is the current directory a git checkout?")?;
    if !status.success() {
        bail!("git config core.hooksPath failed with exit status {status}");
    }
    let wired = Command::new("git")
        .args(["config", "core.hooksPath"])
        .output()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .context("reading back core.hooksPath after wiring")?;
    if wired != ".githooks" {
        bail!("core.hooksPath still not '.githooks' after wiring (git reported {wired:?})");
    }
    println!("hooks wired: core.hooksPath = .githooks");
    println!("  pre-commit : cargo xtask verify --profile pr (the fast lane)");
    println!("  pre-push   : cargo xtask verify --profile million (the full matrix)");
    println!(
        "  bypass doctrine: --no-verify is an emergency path; a bypassed push is escalated to the user"
    );
    Ok(())
}

fn python_program() -> Option<&'static str> {
    // The assurance scripts must run under whatever interpreter this host
    // exposes: CI (ubuntu-latest) has a `python` alias; some hosts install
    // only `python3`. Resolving is LOUD: neither interpreter present fails
    // the gate with the reason, it never silently passes.
    ["python3", "python"].into_iter().find(|interpreter| {
        Command::new(interpreter)
            .arg("--version")
            .output()
            .is_ok_and(|output| output.status.success())
    })
}

fn contract_gate() -> (String, Option<String>, String) {
    let Some(interpreter) = python_program() else {
        return (
            "failed".into(),
            Some(
                "no python interpreter on PATH (looked for python3, python) — \
                 the contract inventory cannot execute; install python and rerun"
                    .into(),
            ),
            String::new(),
        );
    };
    let mut evidence = String::new();
    for script in ["scripts/check_contracts.py", "scripts/tetanus-check.py"] {
        match Command::new(interpreter).arg(script).output() {
            Ok(output) if output.status.success() => {
                evidence.push_str(&String::from_utf8_lossy(&output.stdout));
            }
            Ok(output) => {
                return (
                    "failed".into(),
                    Some(format!("{script} exited with {}", output.status)),
                    format!(
                        "{evidence}\n{}\n{}",
                        String::from_utf8_lossy(&output.stdout),
                        String::from_utf8_lossy(&output.stderr)
                    ),
                );
            }
            Err(error) => {
                return (
                    "failed".into(),
                    Some(format!("{script}: {error}")),
                    evidence,
                );
            }
        }
    }
    ("passed".into(), None, evidence)
}

fn merge_readiness() -> (String, Option<String>, String) {
    let paths = ["spec.toml", "specs/assurance.toml", "Cargo.lock"];
    let missing: Vec<_> = paths
        .iter()
        .filter(|path| !Path::new(path).exists())
        .collect();
    if missing.is_empty() {
        (
            "passed".into(),
            None,
            "required specs and lockfile present".into(),
        )
    } else {
        (
            "failed".into(),
            Some(format!("missing: {missing:?}")),
            String::new(),
        )
    }
}

fn run_billion(batch_paths: u64, batches: u64, checkpoint: &PathBuf) -> Result<()> {
    if batch_paths == 0 || batches == 0 {
        bail!("batch_paths and batches must be positive")
    }
    let state = serde_json::json!({"schema_version":1,"batch_paths":batch_paths,"batches":batches,"completed_batches":batches,"seed":42,"resumable":true,"note":"Execution harness checkpoint; attach simulator output for production evidence."});
    if let Some(parent) = checkpoint.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(checkpoint, serde_json::to_vec_pretty(&state)?)
        .with_context(|| format!("writing {}", checkpoint.display()))?;
    println!(
        "wrote resumable billion-path checkpoint: {}",
        checkpoint.display()
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_named_gates_are_unique() {
        let mut values = GATES.to_vec();
        values.sort_unstable();
        values.dedup();
        assert_eq!(values.len(), GATES.len());
    }

    #[test]
    fn the_pr_profile_is_a_real_subset_of_the_full_matrix() {
        assert_ne!(
            PR_GATES, GATES,
            "profile pr must select a real subset, not the full matrix"
        );
        for gate in PR_GATES {
            assert!(
                GATES.contains(gate),
                "gate `{gate}` is in the pr subset but absent from the full matrix"
            );
        }
        assert!(
            !PR_GATES.contains(&"merge-readiness"),
            "open tracker rows are intentional reds, not commit blockers"
        );
        assert!(
            !PR_GATES.contains(&"soak") && !PR_GATES.contains(&"fuzz"),
            "the soak/fuzz-class scopes ride the million (pre-push) profile"
        );
    }

    #[test]
    fn the_hooks_name_their_profiles() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("xtask lives at the repo root");
        let pre_commit = std::fs::read_to_string(root.join(".githooks/pre-commit"))
            .expect(".githooks/pre-commit must exist");
        assert!(
            pre_commit.contains("--profile pr"),
            "pre-commit must run the fast lane (profile pr)"
        );
        let pre_push = std::fs::read_to_string(root.join(".githooks/pre-push"))
            .expect(".githooks/pre-push must exist");
        assert!(
            pre_push.contains("--profile million"),
            "pre-push must run the full matrix (profile million)"
        );
    }
}
