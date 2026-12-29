//! The `seatwise` command-line tool.

#![forbid(unsafe_code)]

use std::process::ExitCode;

use clap::Parser;
use seatwise::cli::{Cli, run};

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // Clap includes unexpected positional arguments in diagnostics. A
        // mistaken `figma login <token>` must not also put it in a log.
        Err(error)
            if error.use_stderr()
                && std::env::args_os()
                    .skip_while(|arg| arg != "figma")
                    .any(|arg| arg == "login") =>
        {
            eprintln!("Use `seatwise figma login` and enter the token only at the hidden prompt.");
            return ExitCode::from(2);
        }
        Err(error) => error.exit(),
    };
    run(&cli)
}
