//! Separate, explicit collection of a Microsoft 365 licensing report for offline import.

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use sha2::{Digest, Sha256};

use super::{
    Profile, Result, Terminal, check_collection_profile, directory_reader::check_output, load,
    write_private_file,
};
use crate::apps::SuiteReader;
use crate::cli::{credential::Credential, managed::read_artifact};
use crate::people::today;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("operation").required(true).args(["login", "logout", "check_only", "out"])))]
pub struct Options {
    /// Microsoft 365 spe-e3 or spe-e5 profile with a verified tenant GUID.
    profile: String,
    /// Store a separate Graph read token in the OS credential manager.
    #[arg(long)]
    login: bool,
    /// Forget the local token for this tenant and SKU. Revoke access separately.
    #[arg(long)]
    logout: bool,
    /// Check today's roster offline. No credential access, network or new files.
    #[arg(long, requires = "roster")]
    check_only: bool,
    /// Read tenant-wide assignments and save only this SKU to a new private JSON file.
    #[arg(long, requires = "roster")]
    out: Option<PathBuf>,
    /// Independent microsoft-licenses CSV for today UTC, including protected and disabled users.
    #[arg(long, conflicts_with_all = ["login", "logout"])]
    roster: Option<PathBuf>,
}

impl Options {
    pub(super) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let profile = load(&self.profile)?;
        let reader = Reader::new(&self.profile, &profile)?;
        match (
            self.login,
            self.logout,
            self.check_only,
            &self.roster,
            &self.out,
        ) {
            (true, false, false, None, None) => reader.login(ui),
            (false, true, false, None, None) => reader.credential.forget(ui),
            (false, false, true, Some(roster), None) => reader.collect(ui, roster, None, false),
            (false, false, false, Some(roster), Some(path)) => {
                reader.collect(ui, roster, Some(path), false)
            }
            _ => Err("choose --login, --logout, or --check-only/--out with --roster".into()),
        }
    }
}

struct Reader<'a> {
    key: &'a str,
    profile: &'a Profile,
    source: SuiteReader<'a>,
    credential: Credential,
}

impl<'a> Reader<'a> {
    fn new(key: &'a str, profile: &'a Profile) -> Result<Self> {
        let source = SuiteReader::new(profile)?;
        let credential = Credential {
            service: "seatwise.app.microsoft-licenses",
            account: source.account(),
            label: "Microsoft 365 license inventory Graph access",
            login: "app microsoft-licenses <profile> --login",
        };
        Ok(Self {
            key,
            profile,
            source,
            credential,
        })
    }

    fn login(&self, ui: &mut Terminal<'_>) -> Result<()> {
        self.credential.save(
            ui,
            "Token not verified. Only an explicit inventory read contacts Graph.",
        )
    }

    fn collect(
        &self,
        ui: &mut Terminal<'_>,
        roster: &Path,
        out: Option<&Path>,
        confirm: bool,
    ) -> Result<()> {
        self.collect_with(ui, roster, out, confirm, || {
            Ok((crate::http::agent(), self.credential.read()?))
        })
    }

    fn collect_with(
        &self,
        ui: &mut Terminal<'_>,
        roster: &Path,
        out: Option<&Path>,
        confirm: bool,
        connect: impl FnOnce() -> Result<(ureq::Agent, zeroize::Zeroizing<String>)>,
    ) -> Result<()> {
        let day = today();
        let read = || read_artifact(roster, "Microsoft 365 roster", 64);
        let bytes = read()?;
        let prepared = self.source.prepare(&bytes, day)?;
        let count = prepared.count();
        let Some(path) = out else {
            writeln!(
                ui.out,
                "Roster checked locally: {count} assignments for {day} UTC. No credential read or vendor contacted. Graph permissions and assignments not verified."
            )?;
            return Ok(());
        };
        check_output(path)?;
        if confirm && !ui.confirm(
            &format!("Read tenant-wide license assignments for {} and save {count} matching users to {}?", self.credential.account, path.to_string_lossy().escape_debug()),
            false,
        )? {
            writeln!(ui.out, "Cancelled. No credential read or vendor contacted.")?;
            return Ok(());
        }
        let recheck = || -> Result<()> {
            check_collection_profile(Some(self.profile), &load(self.key)?)?;
            if read()? != bytes || today() != day {
                return Err(
                    "roster or UTC date changed; check the Microsoft 365 inventory again".into(),
                );
            }
            check_output(path)
        };
        if confirm {
            recheck()?;
        }
        let report = {
            let (agent, token) = connect()?;
            prepared.fetch(&agent, &token)?
        };
        recheck()?;
        write_private_file(path, "Microsoft 365 license report", |mut file| {
            file.write_all(&report)?;
            file.sync_all()?;
            Ok(())
        })?;
        writeln!(
            ui.out,
            "Saved {count} Microsoft 365 assignments for {day} UTC. Import with `app import --format microsoft-licenses`. No activity collected or licenses changed.\nSHA-256: {}",
            crate::hex_digest(Sha256::digest(&report))
        )?;
        Ok(())
    }
}

pub(super) fn guided(ui: &mut Terminal<'_>, key: &str, profile: &Profile) -> Result<()> {
    let reader = Reader::new(key, profile)?;
    ui.step(&format!(
        "Microsoft 365 license inventory / {}",
        reader.credential.account
    ))?;
    writeln!(
        ui.out,
        "Global Graph v1.0: Organization.Read.All and User.Read.All with full license visibility. Reads all users, saves one SKU. No usage or writes to Graph.\n1  Check today's roster offline\n2  Store a read token\n3  Read and save a new private report\n4  Forget the local token"
    )?;
    let live = loop {
        match ui.prompt("Choose 1-4 (Enter to cancel):")?.as_str() {
            "" => return Ok(()),
            "1" => break false,
            "2" => return reader.login(ui),
            "3" => break true,
            "4" => return reader.credential.forget(ui),
            _ => writeln!(ui.out, "Choose a listed reader operation or press Enter.")?,
        }
    };
    let Some(roster) = super::prompt_file(
        ui,
        "Today's independent assignment roster CSV (Enter to cancel):",
        None,
    )?
    else {
        return Ok(());
    };
    if !live {
        return reader.collect(ui, &roster, None, false);
    }
    loop {
        let out = ui.prompt("New private .json path (Enter to cancel):")?;
        if out.is_empty() {
            return Ok(());
        }
        let path = Path::new(&out);
        match check_output(path) {
            Ok(()) => return reader.collect(ui, &roster, Some(path), true),
            Err(reason) => writeln!(ui.out, "{reason}")?,
        }
    }
}
