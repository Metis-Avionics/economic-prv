#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used)]
#![deny(
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::dbg_macro,
    clippy::use_debug
)]

pub mod convergence;
pub mod shocks;
pub mod simulator;

pub use convergence::{
    BatchResult, ControlVariateAccumulator, ConvergenceAccumulator, ConvergenceEstimate,
    derive_batch_seed,
};
pub use shocks::{ShockSpec, ShockType};
pub use simulator::{MonteCarloProbabilities, MonteCarloResults, Simulator};

pub use prv_core::{Control, State};
pub use prv_filter::Ekf;
