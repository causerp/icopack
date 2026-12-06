//! CLI front end for `icopack`.
//!
//! The library half exists so the planned `icopack-gui` binary can reuse the
//! same option types and routing instead of duplicating them.

// The codebase uses explicit `return` for early exits; this is a style choice.
#![allow(clippy::needless_return)]

use std::process::ExitCode;

use clap::Parser;

pub mod cli;
pub mod profiles;
pub mod run;

#[cfg(test)]
mod test_support;

pub use cli::Cli;
pub use profiles::{MacProfile, WinProfile};
pub use run::run;

/// Parse arguments, run, and map errors to the process exit code.
pub fn main_entry() -> ExitCode {
    let cli = Cli::parse();
    return match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    };
}
