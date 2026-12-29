//! Command-line interface.

use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Local-first Figma seat auditing and license optimization.
#[derive(Debug, Parser)]
#[command(
    name = "seatwise",
    version,
    arg_required_else_help = true,
    long_about = "Seatwise audits Figma seat usage from your People CSV export and recommends \
                  seat changes with the evidence behind them.\n\n\
                  Seatwise is in early development. This release does not read exports, \
                  change seats or make network calls yet. Seatwise never deactivates people \
                  or removes them from your organization."
)]
pub struct Cli {
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// Subcommands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Subcommand)]
pub enum Command {
    /// Audit seat usage from a Figma People CSV export (not implemented yet).
    Audit,
    /// Create a seatwise.toml configuration file (not implemented yet).
    Init,
    /// Check your setup and configuration (not implemented yet).
    Doctor,
}

impl Command {
    /// The subcommand as typed on the command line.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Command::Audit => "audit",
            Command::Init => "init",
            Command::Doctor => "doctor",
        }
    }
}

/// Runs a parsed command line and returns the process exit code.
pub fn run(cli: &Cli) -> ExitCode {
    eprintln!(
        "seatwise {}: not implemented yet. Seatwise is in early development; \
         see the roadmap in the README.",
        cli.command.name()
    );
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn command_definition_is_valid() {
        Cli::command().debug_assert();
    }

    #[test]
    fn parses_each_subcommand() {
        for command in [Command::Audit, Command::Init, Command::Doctor] {
            let cli = Cli::try_parse_from(["seatwise", command.name()]).unwrap();
            assert_eq!(cli.command, command);
        }
    }
}
