//! The `seatwise` command-line tool.

#![forbid(unsafe_code)]

use std::io::IsTerminal;
use std::process::ExitCode;

use clap::Parser;
use seatwise::cli::{Cli, run};

fn main() -> ExitCode {
    if std::env::args_os().len() == 1
        && std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal()
    {
        return run(&Cli::parse_from(["seatwise", "app"]));
    }
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // Clap includes unexpected positional arguments in diagnostics. A
        // mistaken `login <token>` must not also put it in a log.
        Err(error)
            if error.use_stderr()
                && std::env::args_os()
                    .skip_while(|arg| {
                        !matches!(
                            arg.to_str(),
                            Some(
                                "figma"
                                    | "okta"
                                    | "entra"
                                    | "provider"
                                    | "activity"
                                    | "notify"
                                    | "app"
                            )
                        )
                    })
                    .any(|arg| arg == "login") =>
        {
            eprintln!("Run the login command and enter the token only at the hidden prompt.");
            return ExitCode::from(2);
        }
        Err(error) => error.exit(),
    };
    run(&cli)
}
