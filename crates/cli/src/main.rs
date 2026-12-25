#![allow(
    clippy::needless_raw_string_hashes,
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::let_underscore_must_use
)]
#![forbid(unsafe_code)]

use clap::{Parser, Subcommand};
use nalgebra::SMatrix;
use prv_core::State;
use prv_monte_carlo::{
    BatchResult, ControlVariateAccumulator, ConvergenceAccumulator, Simulator, derive_batch_seed,
};
use prv_pipeline::{
    BlackScholesInput, Conclusion, ExperimentManifest, ExperimentReport, ReportBundle,
    black_scholes, monte_carlo_option,
};
use rayon::prelude::*;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::time::Instant;
use toml_edit::DocumentMut;

mod cache;
use cache::CliCache;

#[derive(Parser)]
#[command(name = "prv-cli")]
#[command(about = "PRV Spec-and-Go CLI", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    Spec {
        #[command(subcommand)]
        command: SpecCommands,
    },
    Living {
        #[command(subcommand)]
        command: LivingCommands,
    },
    Session {
        #[command(subcommand)]
        command: SessionCommands,
    },
    Experiment {
        #[command(subcommand)]
        command: ExperimentCommands,
    },
    Status,
}

#[derive(Subcommand)]
enum SpecCommands {
    Start,
    Validate,
    Plan,
}

#[derive(Subcommand)]
enum LivingCommands {
    Update,
}

#[derive(Subcommand)]
enum SessionCommands {
    Handover,
}

#[derive(Subcommand)]
enum ExperimentCommands {
    ValidateManifest {
        file: String,
    },
    Report {
        manifest: String,
        output: String,
    },
    Run {
        manifest: String,
        output: String,
    },
    Convergence {
        #[arg(long)]
        manifest: String,
        #[arg(long, default_value_t = 1_000_000_000)]
        total_paths: u64,
        #[arg(long, default_value_t = 1_000_000)]
        batch_paths: u64,
        #[arg(long)]
        checkpoint: String,
        #[arg(long)]
        output: String,
        #[arg(long, default_value_t = false)]
        resume: bool,
        #[arg(long, default_value = "deterministic-parallel")]
        execution: String,
        #[arg(long)]
        workers: Option<usize>,
        #[arg(long, default_value_t = 2)]
        max_in_flight: usize,
    },
}

fn main() {
    let cli = Cli::parse();
    let cache = CliCache::new();

    match &cli.command {
        Commands::Spec { command } => match command {
            SpecCommands::Start => println!("Starting spec..."),
            SpecCommands::Validate => validate_spec(&cache),
            SpecCommands::Plan => println!("Planning mode..."),
        },
        Commands::Living { command } => match command {
            LivingCommands::Update => update_living(&cache),
        },
        Commands::Session { command } => match command {
            SessionCommands::Handover => session_handover(&cache),
        },
        Commands::Experiment { command } => match command {
            ExperimentCommands::ValidateManifest { file } => validate_manifest(file),
            ExperimentCommands::Report { manifest, output } => generate_report(manifest, output),
            ExperimentCommands::Run { manifest, output } => run_experiment(manifest, output),
            ExperimentCommands::Convergence {
                manifest,
                total_paths,
                batch_paths,
                checkpoint,
                output,
                resume,
                execution,
                workers,
                max_in_flight,
            } => convergence(
                manifest,
                *total_paths,
                *batch_paths,
                checkpoint,
                output,
                *resume,
                execution,
                *workers,
                *max_in_flight,
            ),
        },
        Commands::Status => print_status(&cache),
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ConvergenceCheckpoint {
    version: u32,
    manifest_id: String,
    snapshot_id: String,
    seed: u64,
    total_paths: u64,
    batch_paths: u64,
    horizon: usize,
    completed_batches: u64,
    raw: ConvergenceAccumulator,
    control_variate: ControlVariateAccumulator,
    antithetic: ConvergenceAccumulator,
}

#[allow(
    clippy::too_many_lines,
    clippy::too_many_arguments,
    clippy::suspicious_operation_groupings,
    clippy::cast_precision_loss
)]
fn convergence(
    manifest_file: &str,
    total_paths: u64,
    batch_paths: u64,
    checkpoint: &str,
    output: &str,
    resume: bool,
    execution: &str,
    workers: Option<usize>,
    max_in_flight: usize,
) {
    let result = (|| -> Result<(), String> {
        if total_paths == 0 || batch_paths == 0 || !total_paths.is_multiple_of(batch_paths) {
            return Err("total-paths must be a positive multiple of batch-paths".into());
        }
        if !batch_paths.is_multiple_of(2) {
            return Err("antithetic mode requires an even batch size".into());
        }
        if max_in_flight == 0 {
            return Err("max-in-flight must be positive".into());
        }
        if !matches!(
            execution,
            "serial" | "deterministic-parallel" | "throughput"
        ) {
            return Err("execution must be serial, deterministic-parallel, or throughput".into());
        }
        let manifest: ExperimentManifest =
            serde_json::from_str(&fs::read_to_string(manifest_file).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        manifest.validate()?;
        let e = manifest
            .economic_monte_carlo
            .as_ref()
            .ok_or("economic_monte_carlo configuration is required")?;
        let batches = total_paths / batch_paths;
        let mut cp = if resume && Path::new(checkpoint).exists() {
            serde_json::from_str::<ConvergenceCheckpoint>(
                &fs::read_to_string(checkpoint).map_err(|x| x.to_string())?,
            )
            .map_err(|x| format!("invalid checkpoint: {x}"))?
        } else {
            ConvergenceCheckpoint {
                version: 1,
                manifest_id: manifest.id.clone(),
                snapshot_id: manifest.snapshot_id.clone(),
                seed: e.seed,
                total_paths,
                batch_paths,
                horizon: e.horizon,
                completed_batches: 0,
                raw: ConvergenceAccumulator::new(),
                control_variate: ControlVariateAccumulator::new(),
                antithetic: ConvergenceAccumulator::new(),
            }
        };
        if cp.manifest_id != manifest.id
            || cp.snapshot_id != manifest.snapshot_id
            || cp.seed != e.seed
            || cp.total_paths != total_paths
            || cp.batch_paths != batch_paths
            || cp.horizon != e.horizon
        {
            return Err("checkpoint configuration mismatch".into());
        }
        let mean = State::new(
            e.state_mean[0],
            e.state_mean[1],
            e.state_mean[2],
            e.state_mean[3],
            e.state_mean[4],
            e.state_mean[5],
            e.state_mean[6],
            e.state_mean[7],
        );
        let covariance = SMatrix::<f64, 8, 8>::from_fn(|r, c| e.covariance[r][c]);
        let compute_batch = |batch: u64| -> Result<BatchResult, String> {
            let seed = derive_batch_seed(e.seed, batch);
            let sim = Simulator::new(seed);
            let mut raw = ConvergenceAccumulator::new();
            let mut control_variate = ControlVariateAccumulator::new();
            let mut antithetic = ConvergenceAccumulator::new();
            sim.stream_antithetic_pairs(
                &mean,
                &covariance,
                (batch_paths / 2) as usize,
                e.horizon,
                &e.shocks,
                |a, b, control| {
                    let av = *a.as_vector();
                    let bv = *b.as_vector();
                    let x = [av[0], av[1], av[2], av[3], av[4], av[5], av[6], av[7]];
                    let y = [bv[0], bv[1], bv[2], bv[3], bv[4], bv[5], bv[6], bv[7]];
                    let points = e.horizon as u64 + 1;
                    raw.add(x, points)
                        .map_err(|_| prv_core::PrvError::NonPsdCovariance)?;
                    raw.add(y, points)
                        .map_err(|_| prv_core::PrvError::NonPsdCovariance)?;
                    control_variate
                        .add(x, control, points)
                        .map_err(|_| prv_core::PrvError::NonPsdCovariance)?;
                    control_variate
                        .add(
                            y,
                            [
                                -control[0],
                                -control[1],
                                -control[2],
                                -control[3],
                                -control[4],
                                -control[5],
                                -control[6],
                                -control[7],
                            ],
                            points,
                        )
                        .map_err(|_| prv_core::PrvError::NonPsdCovariance)?;
                    antithetic
                        .add(std::array::from_fn(|i| x[i].midpoint(y[i])), points)
                        .map_err(|_| prv_core::PrvError::NonPsdCovariance)?;
                    Ok(())
                },
            )
            .map_err(|x| x.to_string())?;
            Ok(BatchResult {
                batch_index: batch,
                seed,
                raw,
                control_variate,
                antithetic,
            })
        };
        let start = cp.completed_batches;
        let started_at = Instant::now();
        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(workers.unwrap_or_else(rayon::current_num_threads))
            .build()
            .map_err(|e| e.to_string())?;
        let mut batch = start;
        while batch < batches {
            let end = (batch + max_in_flight as u64).min(batches);
            let indices: Vec<u64> = (batch..end).collect();
            let results = if execution == "serial" {
                indices
                    .iter()
                    .map(|&i| compute_batch(i))
                    .collect::<Result<Vec<_>, _>>()?
            } else {
                pool.install(|| {
                    indices
                        .par_iter()
                        .map(|&i| compute_batch(i))
                        .collect::<Result<Vec<_>, _>>()
                })?
            };
            for result in results {
                result.validate(batch, derive_batch_seed(e.seed, batch))?;
                cp.raw.merge(&result.raw)?;
                cp.control_variate.merge(&result.control_variate)?;
                cp.antithetic.merge(&result.antithetic)?;
                cp.completed_batches = batch + 1;
                if execution != "throughput" {
                    let bytes = serde_json::to_vec_pretty(&cp).map_err(|x| x.to_string())?;
                    let tmp = format!("{checkpoint}.tmp");
                    fs::write(&tmp, bytes).map_err(|x| x.to_string())?;
                    fs::rename(tmp, checkpoint).map_err(|x| x.to_string())?;
                }
                batch += 1;
            }
        }
        let mut report = json!({"run_configuration":{"manifest":manifest.id,"snapshot_id":manifest.snapshot_id,"seed":e.seed,"batch_seed":"splitmix64(manifest_seed + golden_ratio + batch_index * stream_constant)","total_paths":total_paths,"batch_paths":batch_paths,"completed_batches":cp.completed_batches,"horizon":e.horizon,"state_time_points":total_paths*(e.horizon as u64+1)},"raw":cp.raw.estimate(),"control_variate":cp.control_variate.estimate(),"antithetic":cp.antithetic.estimate(),"walk_forward":{"status":"not_run","note":"Convergence validates computation, not the economic hypothesis."},"diagnostics":{"failure_paths":[],"inconclusive_paths":["Numerical convergence does not establish macroeconomic causality."],"forecasting":"separate","execution_risk":"separate","process_quality":"checkpointed and deterministic"}});
        if execution == "throughput" {
            report["diagnostics"]["throughput_metrics"] = json!({
                "evidence_status": "diagnostic_only",
                "elapsed_ms": started_at.elapsed().as_millis(),
                "completed_batches": cp.completed_batches.saturating_sub(start),
                "paths_per_second": (total_paths.saturating_sub(start * batch_paths)) as f64 / started_at.elapsed().as_secs_f64().max(f64::MIN_POSITIVE),
                "worker_count": workers.unwrap_or_else(rayon::current_num_threads),
                "max_in_flight": max_in_flight,
                "batch_latency_ms": started_at.elapsed().as_secs_f64() * 1000.0 / (cp.completed_batches.saturating_sub(start).max(1) as f64)
            });
        }
        let content = if Path::new(output)
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("json"))
        {
            serde_json::to_string_pretty(&report).map_err(|x| x.to_string())?
        } else {
            format!(
                "# Convergence report\n\n## Run configuration\n\n```json\n{}\n```\n\n## Estimates\n\nRaw, control-variate, and antithetic estimates are included in the JSON configuration above.\n\nNumerical convergence validates computation, not the economic hypothesis.\n",
                serde_json::to_string_pretty(&report).map_err(|x| x.to_string())?
            )
        };
        fs::write(output, content).map_err(|x| x.to_string())?;
        Ok(())
    })();
    if let Err(e) = result {
        eprintln!("Convergence failed: {e}");
        std::process::exit(2);
    }
    println!("Convergence report written: {output}");
}

fn validate_manifest(file: &str) {
    match fs::read_to_string(file)
        .map_err(|error| error.to_string())
        .and_then(|raw| {
            serde_json::from_str::<ExperimentManifest>(&raw).map_err(|error| error.to_string())
        })
        .and_then(|manifest| manifest.validate())
    {
        Ok(()) => println!("Manifest valid: {file}"),
        Err(error) => {
            eprintln!("Manifest invalid: {error}");
            std::process::exit(2);
        }
    }
}

fn generate_report(manifest_file: &str, output: &str) {
    let result = fs::read_to_string(manifest_file)
        .map_err(|error| error.to_string())
        .and_then(|raw| serde_json::from_str::<ExperimentManifest>(&raw).map_err(|error| error.to_string()))
        .and_then(|manifest| {
            manifest.validate()?;
            let report = ExperimentReport {
                manifest_id: manifest.id.clone(),
                conclusion: Conclusion::Inconclusive,
                findings: vec!["Report scaffold created; model results must be attached by the experiment runner.".into()],
                failed_paths: Vec::new(),
                inconclusive_paths: vec!["forecasting and policy tracks have not been run".into()],
            };
            let bundle = ReportBundle { manifest, report, results: None };
            let content = if Path::new(output)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
            {
                bundle.to_json()
            } else {
                bundle.to_markdown()
            };
            fs::write(output, content).map_err(|error| error.to_string())
        });
    match result {
        Ok(()) => println!("Report written: {output}"),
        Err(error) => {
            eprintln!("Report generation failed: {error}");
            std::process::exit(2);
        }
    }
}

fn run_experiment(manifest_file: &str, output: &str) {
    let result = fs::read_to_string(manifest_file).map_err(|e| e.to_string())
        .and_then(|raw| serde_json::from_str::<ExperimentManifest>(&raw).map_err(|e| e.to_string()))
        .and_then(|manifest| {
            manifest.validate()?;
            if let Some(backtest) = &manifest.backtest {
                let result = prv_pipeline::backtest::run(backtest, &manifest.snapshot_id)?;
                let results = json!({"walk_forward": result, "caveats": ["Forecasting, execution risk, and process quality are separate diagnostics; none establishes macroeconomic causality."]});
                let report = ExperimentReport { manifest_id: manifest.id.clone(), conclusion: Conclusion::Inconclusive, findings: vec!["Historical walk-forward backtest completed with leakage checks.".into()], failed_paths: Vec::new(), inconclusive_paths: vec!["Backtest diagnostics are not causal evidence.".into()] };
                let bundle = ReportBundle { manifest, report, results: Some(results) };
                let content = if Path::new(output).extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) { bundle.to_json() } else { bundle.to_markdown() };
                return fs::write(output, content).map_err(|e| e.to_string());
            }
            let economic = manifest.economic_monte_carlo.as_ref().ok_or_else(|| "economic_monte_carlo configuration is required for experiment run".to_string())?;
            let mean = State::new(economic.state_mean[0], economic.state_mean[1], economic.state_mean[2], economic.state_mean[3], economic.state_mean[4], economic.state_mean[5], economic.state_mean[6], economic.state_mean[7]);
            let covariance = SMatrix::<f64, 8, 8>::from_fn(|r, c| economic.covariance[r][c]);
            let economic_result = Simulator::new(economic.seed).simulate(&mean, &covariance, economic.path_count, economic.horizon, &economic.shocks).map_err(|e| e.to_string())?;
            let mut results = json!({"economic_monte_carlo": economic_result});
            if let Some(pricing) = &manifest.pricing {
                let input = BlackScholesInput { spot: pricing.spot, strike: pricing.strike, risk_free_rate: pricing.risk_free_rate, volatility: pricing.volatility, maturity: pricing.maturity, option_kind: pricing.option_kind, dividend_yield: pricing.dividend_yield };
                let analytic = black_scholes(&input).map_err(|e| e.to_string())?;
                let simulation = monte_carlo_option(&input, pricing.path_count, pricing.seed).map_err(|e| e.to_string())?;
                let difference = simulation.price - analytic.price;
                results["black_scholes"] = json!({"analytic": analytic, "monte_carlo": simulation, "absolute_difference": difference.abs(), "relative_difference": difference.abs()/analytic.price.abs().max(f64::MIN_POSITIVE), "caveat": "Exploratory financial-risk calculation; assumes lognormal geometric-Brownian pricing dynamics and does not establish macro causality."});
            }
            let report = ExperimentReport { manifest_id: manifest.id.clone(), conclusion: Conclusion::Inconclusive, findings: vec!["Economic Monte Carlo results attached.".into()], failed_paths: Vec::new(), inconclusive_paths: vec!["Economic and financial-risk calculations are not causal evidence.".into()] };
            let bundle = ReportBundle { manifest, report, results: Some(results) };
            let content = if Path::new(output).extension().is_some_and(|e| e.eq_ignore_ascii_case("json")) { bundle.to_json() } else { bundle.to_markdown() };
            fs::write(output, content).map_err(|e| e.to_string())
        });
    if let Err(error) = result {
        eprintln!("Experiment run failed: {error}");
        std::process::exit(2);
    }
    println!("Experiment results written: {output}");
}

#[allow(
    clippy::too_many_lines,
    clippy::cognitive_complexity,
    clippy::shadow_reuse
)]
fn validate_spec(cache: &CliCache) {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let spec_path = Path::new("spec.toml");
    let specs_dir = Path::new("specs");

    if !spec_path.exists() {
        errors.push("spec.toml not found".to_string());
        print_validation_results(&errors, &warnings);
        return;
    }

    if !specs_dir.exists() {
        errors.push("specs/ directory not found".to_string());
        print_validation_results(&errors, &warnings);
        return;
    }

    let spec_content = match cache.get("spec:spec.toml") {
        Some(cached) => cached,
        None => match fs::read_to_string(spec_path) {
            Ok(c) => {
                cache.set("spec:spec.toml", c.clone());
                c
            }
            Err(e) => {
                errors.push(format!("Failed to read spec.toml: {e}"));
                print_validation_results(&errors, &warnings);
                return;
            }
        },
    };

    let spec_doc = match spec_content.parse::<DocumentMut>() {
        Ok(d) => d,
        Err(e) => {
            errors.push(format!("spec.toml is not valid TOML: {e}"));
            print_validation_results(&errors, &warnings);
            return;
        }
    };

    let required_top_sections = [
        "project",
        "dependencies",
        "workspace",
        "numerical_stack",
        "quality",
    ];
    for section in &required_top_sections {
        if spec_doc.get(section).is_none() {
            errors.push(format!(
                "Missing required section: [{section}] in spec.toml"
            ));
        }
    }

    let project = spec_doc.get("project");
    if let Some(project) = project {
        let required_project_keys = [
            "name",
            "version",
            "edition",
            "rust_version",
            "license",
            "description",
        ];
        for key in &required_project_keys {
            if project.get(key).is_none() {
                errors.push(format!("Missing required key: project.{key} in spec.toml"));
            }
        }
    }

    let workspace = spec_doc.get("workspace");
    if let Some(workspace) = workspace
        && workspace.get("members").is_none()
    {
        errors.push("Missing required key: workspace.members in spec.toml".to_string());
    }

    let quality = spec_doc.get("quality");
    if let Some(quality) = quality {
        let required_quality_keys = ["formatting", "linting", "forbid_unsafe", "tests_required"];
        for key in &required_quality_keys {
            if quality.get(key).is_none() {
                errors.push(format!("Missing required key: quality.{key} in spec.toml"));
            }
        }
    }

    let spec_files = match fs::read_dir(specs_dir) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().to_string();
                Path::new(&name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("toml"))
                    .then_some(name)
            })
            .collect::<Vec<_>>(),
        Err(error) => {
            errors.push(format!("Failed to read specs/ directory: {error}"));
            Vec::new()
        }
    };

    for spec_file in &spec_files {
        let path = specs_dir.join(spec_file);
        if !path.exists() {
            errors.push(format!("Missing spec file: specs/{spec_file}"));
            continue;
        }
        let cache_key = format!("spec:{spec_file}");
        let content = match cache.get(&cache_key) {
            Some(cached) => cached,
            None => match fs::read_to_string(&path) {
                Ok(c) => {
                    cache.set(&cache_key, c.clone());
                    c
                }
                Err(e) => {
                    errors.push(format!("Failed to read specs/{spec_file}: {e}"));
                    continue;
                }
            },
        };
        if content.parse::<DocumentMut>().is_err() {
            errors.push(format!("specs/{spec_file} is not valid TOML"));
        }
    }

    if let Some(deps) = spec_doc.get("dependencies").and_then(|d| d.as_table()) {
        for (dep_name, dep_value) in deps {
            if let Some(dep_table) = dep_value.as_table() {
                if dep_table.get("crate_name").is_none() {
                    warnings.push(format!("Dependency '{dep_name}' missing crate_name field"));
                }
                if dep_table.get("source").is_none() {
                    warnings.push(format!("Dependency '{dep_name}' missing source field"));
                }
            }
        }
    }

    if let Some(workspace_members) = workspace
        .and_then(|w| w.get("members"))
        .and_then(|m| m.as_array())
    {
        for member in workspace_members {
            if let Some(member_str) = member.as_str() {
                let member_path = Path::new(member_str);
                if !member_path.exists() {
                    errors.push(format!(
                        "Workspace member path does not exist: {member_str}"
                    ));
                }
            }
        }
    }

    print_validation_results(&errors, &warnings);
}

fn print_validation_results(errors: &[String], warnings: &[String]) {
    if errors.is_empty() && warnings.is_empty() {
        println!("Validation passed: all checks successful");
        return;
    }

    if !errors.is_empty() {
        println!("Validation failed with {} error(s):", errors.len());
        for error in errors {
            println!("  ERROR: {error}");
        }
    }

    if !warnings.is_empty() {
        println!("Validation completed with {} warning(s):", warnings.len());
        for warning in warnings {
            println!("  WARNING: {warning}");
        }
    }
}

#[allow(clippy::too_many_lines, clippy::shadow_reuse)]
fn update_living(cache: &CliCache) {
    println!("Updating living documents...");
    let docs_dir = Path::new("docs");
    if !docs_dir.exists() {
        let _ = fs::create_dir_all(docs_dir);
    }

    let root = Path::new(".");
    let spec_path = root.join("spec.toml");
    let _specs_dir = root.join("specs");
    let living_path = root.join("living.toml");

    let project_desc = cache
        .get("cli:spec.toml")
        .unwrap_or_else(|| {
            let content = fs::read_to_string(&spec_path).unwrap_or_default();
            cache.set("cli:spec.toml", content.clone());
            content
        })
        .parse::<DocumentMut>()
        .ok()
        .and_then(|d| {
            d.get("project").and_then(|p| {
                p.get("description")
                    .and_then(|n| n.as_str().map(String::from))
            })
        })
        .unwrap_or_else(|| "PRV Spec-and-Go workspace".to_string());

    let mut crate_descriptions: Vec<String> = Vec::new();
    let crate_dir = root.join("crates");
    if let Ok(entries) = fs::read_dir(&crate_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                let readme = p.join("README.md");
                let desc = fs::read_to_string(&readme)
                    .ok()
                    .and_then(|s| {
                        s.lines()
                            .next()
                            .map(|l| l.trim_start_matches('#').trim().to_string())
                    })
                    .unwrap_or_else(|| name.to_string());
                crate_descriptions.push(format!("- `crates/{name}` - {desc}"));
            }
        }
    }
    crate_descriptions.sort();

    let changelog_entries = fs::read_to_string(&living_path)
        .ok()
        .map(|raw| {
            let mut entries = Vec::new();
            for line in raw.lines() {
                let line = line.trim();
                if !line.starts_with('{') && !line.starts_with("type") {
                    continue;
                }
                let etype = line
                    .split("type = \"")
                    .nth(1)
                    .and_then(|s| s.split('"').next())
                    .unwrap_or("");
                let desc = line
                    .split("description = \"")
                    .nth(1)
                    .and_then(|s| s.split('"').next())
                    .unwrap_or("");
                let scope = line
                    .split("scope = \"")
                    .nth(1)
                    .and_then(|s| s.split('"').next())
                    .unwrap_or("");
                if !etype.is_empty() || !desc.is_empty() {
                    entries.push(format!("- {etype}: {desc} (`{scope}`)"));
                }
            }
            entries
        })
        .unwrap_or_default();

    let living_md = format!(
        "# Living Documentation\n\n\
         This file is auto-generated by `prv-cli living update`.\n\n\
         ## Project Overview\n\n\
         {project_desc}\n\n\
         ## Architecture\n\n\
         {}\n\n\
         ## Dependencies\n\n\
         - thesix 0.2 (data-access-and-cache-abstraction)\n\
         - themql-runtime 0.1 (message-query-and-dispatch)\n\
         - nalgebra 0.35, ndarray 0.17, rand 0.10, rand_distr 0.6, statrs 0.19\n\
         - serde 1, thiserror 2, clap 4, csv 1.3, chrono 0.4\n",
        crate_descriptions.join("\n")
    );

    let changelog_md = format!(
        "# Changelog\n\n\
         This file is auto-generated by `prv-cli living update`.\n\n\
         ## From living.toml\n\n\
         {}\n",
        if changelog_entries.is_empty() {
            "- (no entries yet)".to_string()
        } else {
            changelog_entries.join("\n")
        }
    );

    let _ = fs::write(docs_dir.join("living.md"), living_md);
    let _ = fs::write(docs_dir.join("changelog.md"), changelog_md);
    println!("Updated docs/living.md and docs/changelog.md from spec.toml + living.toml");
}

#[allow(clippy::too_many_lines, clippy::shadow_reuse)]
fn session_handover(cache: &CliCache) {
    println!("Writing handover...");
    let docs_dir = Path::new("docs");
    if !docs_dir.exists() {
        let _ = fs::create_dir_all(docs_dir);
    }

    let living_path = Path::new("living.toml");
    let raw = cache.get("cli:living.toml").unwrap_or_else(|| {
        let content = fs::read_to_string(living_path).unwrap_or_default();
        cache.set("cli:living.toml", content.clone());
        content
    });
    let (handover_md, session_md) = raw
        .parse::<DocumentMut>()
        .ok()
        .map_or_else(
            || {
                (
                    "# Handover\n\n- (living.toml unreadable)\n".to_string(),
                    "# Session\n\n- (living.toml unreadable)\n".to_string(),
                )
            },
            |d| {
                let handover = d.get("handover");
                let summary = handover.and_then(|h| h.get("summary")).and_then(|v| v.as_str()).unwrap_or("");
                let status = handover.and_then(|h| h.get("status")).and_then(|v| v.as_str()).unwrap_or("");
                let phase = handover.and_then(|h| h.get("phase")).and_then(|v| v.as_str()).unwrap_or("");
                let last_updated = handover.and_then(|h| h.get("last_updated")).and_then(|v| v.as_str()).unwrap_or("");
                let next_action = handover.and_then(|h| h.get("next_action")).and_then(|v| v.as_str()).unwrap_or("");

                let completed: Vec<String> = handover
                    .and_then(|h| h.get("completed"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|entry| entry.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();

                let changed: Vec<String> = handover
                    .and_then(|h| h.get("changed"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|entry| entry.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();

                let validated: Vec<String> = handover
                    .and_then(|h| h.get("validated"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|entry| entry.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();

                let remaining: Vec<String> = handover
                    .and_then(|h| h.get("remaining"))
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|entry| entry.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();

                let bullets = |xs: &[String]| {
                    if xs.is_empty() {
                        "None.".to_string()
                    } else {
                        xs.iter().map(|x| format!("- {x}")).collect::<Vec<_>>().join("\n")
                    }
                };

                let handover_md = format!(
                    "# Handover\n\n\
                     This file is auto-generated by `prv-cli session handover` from `living.toml`.\n\n\
                     ## Status\n\n\
                     - Status: {status}\n\
                     - Phase: {phase}\n\
                     - Last updated: {last_updated}\n\n\
                     ## Summary\n\n\
                     {summary}\n\n\
                     ## Completed\n\n\
                     {}\n\n\
                     ## Changed\n\n\
                     {}\n\n\
                     ## Validated\n\n\
                     {}\n\n\
                     ## Remaining\n\n\
                     {}\n\n\
                     ## Next Action\n\n\
                     {next_action}\n",
                    bullets(&completed),
                    bullets(&changed),
                    bullets(&validated),
                    bullets(&remaining),
                );

                let session_md = format!(
                    "# Session\n\n\
                     - Last updated: {last_updated}\n\
                     - Phase: {phase}\n\
                     - Status: {status}\n\n\
                     ## Summary\n\n\
                     {summary}\n\n\
                     ## Remaining\n\n\
                     {}\n",
                    bullets(&remaining)
                );

                (handover_md, session_md)
            },
        );

    let _ = fs::write(docs_dir.join("handover.md"), handover_md);
    let _ = fs::write(docs_dir.join("session.md"), session_md);
    println!("Updated docs/handover.md and docs/session.md from living.toml");
}

fn print_status(cache: &CliCache) {
    println!("PRV Spec-and-Go Workspace Status");
    println!("==================================");
    let root = Path::new(".");
    let living_path = root.join("living.toml");
    let raw = cache.get("cli:living.toml").unwrap_or_else(|| {
        let content = fs::read_to_string(&living_path).unwrap_or_default();
        cache.set("cli:living.toml", content.clone());
        content
    });
    if let Ok(doc) = raw.parse::<DocumentMut>() {
        let handover = doc.get("handover");
        if let Some(h) = handover {
            println!(
                "Phase: {}",
                h.get("phase").and_then(|v| v.as_str()).unwrap_or("?")
            );
            println!(
                "Status: {}",
                h.get("status").and_then(|v| v.as_str()).unwrap_or("?")
            );
            println!(
                "Last updated: {}",
                h.get("last_updated")
                    .and_then(|v| v.as_str())
                    .unwrap_or("?")
            );
            if let Some(next) = h.get("next_action").and_then(|v| v.as_str()) {
                println!("Next action: {next}");
            }
        }
    }
    println!("Crates: core, filter, monte_carlo, policy, geometry, data, evaluation, cli");
    println!("Specs loaded from: specs/*.toml");
    println!("Living docs: docs/living.md, docs/changelog.md, docs/session.md, docs/handover.md");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_and_spec_commands_parse() {
        let cli = Cli::try_parse_from(["prv-cli", "status"]).unwrap();
        assert!(matches!(cli.command, Commands::Status));
        let cli = Cli::try_parse_from(["prv-cli", "spec", "validate"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Spec {
                command: SpecCommands::Validate
            }
        ));
    }

    #[test]
    fn convergence_defaults_are_the_recorded_harness_defaults() {
        let cli = Cli::try_parse_from([
            "prv-cli",
            "experiment",
            "convergence",
            "--manifest",
            "m.toml",
            "--checkpoint",
            "c.json",
            "--output",
            "o.json",
        ])
        .unwrap();
        let Commands::Experiment {
            command:
                ExperimentCommands::Convergence {
                    total_paths,
                    batch_paths,
                    resume,
                    execution,
                    workers,
                    max_in_flight,
                    ..
                },
        } = cli.command
        else {
            panic!("expected convergence command");
        };
        assert_eq!(total_paths, 1_000_000_000);
        assert_eq!(batch_paths, 1_000_000);
        assert!(!resume);
        assert_eq!(execution, "deterministic-parallel");
        assert_eq!(workers, None);
        assert_eq!(max_in_flight, 2);
    }

    #[test]
    fn unknown_commands_and_missing_args_are_rejected() {
        assert!(Cli::try_parse_from(["prv-cli", "bogus"]).is_err());
        assert!(Cli::try_parse_from(["prv-cli", "experiment", "convergence"]).is_err());
    }

    #[test]
    fn convergence_checkpoint_serde_roundtrips() {
        let checkpoint = ConvergenceCheckpoint {
            version: 1,
            manifest_id: "manifest".to_string(),
            snapshot_id: "snapshot".to_string(),
            seed: 42,
            total_paths: 1_000_000,
            batch_paths: 1_000,
            horizon: 10,
            completed_batches: 3,
            raw: ConvergenceAccumulator::default(),
            control_variate: ControlVariateAccumulator::default(),
            antithetic: ConvergenceAccumulator::default(),
        };
        let json = serde_json::to_string(&checkpoint).unwrap();
        let restored: ConvergenceCheckpoint = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.version, 1);
        assert_eq!(restored.manifest_id, "manifest");
        assert_eq!(restored.seed, 42);
        assert_eq!(restored.completed_batches, 3);
        assert_eq!(restored.raw, checkpoint.raw);
        assert_eq!(restored.control_variate, checkpoint.control_variate);
    }
}
