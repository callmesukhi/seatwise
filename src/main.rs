//! The `seatwise` command-line tool.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::Parser;
use seatwise::cli::{Cli, run};

fn main() -> ExitCode {
    run(&Cli::parse())
}
