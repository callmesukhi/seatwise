use std::fs;
use std::io::Write;
use std::path::Path;

use jiff::civil::Date;

use super::{Policy, Profile, Result, Terminal, parse_date, write_private_file};
use crate::apps::usage::Adapter;
use crate::apps::{EvidenceDate, SourceKind};
use crate::cli::credential::Credential;
use crate::people::today;

pub(super) struct Reader<'a> {
    key: &'a str,
    profile: &'a Profile,
    account: &'a str,
    policy: &'a Policy,
    credential: Credential,
}

impl<'a> Reader<'a> {
    pub(super) fn new(key: &'a str, profile: &'a Profile) -> Result<Self> {
        let account = profile
            .account
            .as_deref()
            .ok_or("set account in the application profile first")?;
        let policy = profile
            .policy
            .as_ref()
            .ok_or("use the Figma connection commands instead")?;
        Ok(Self {
            key,
            profile,
            account,
            policy,
            credential: Credential {
                service: "seatwise.app.activity",
                account: format!("{}:{}:{account}", profile.application, profile.workspace),
                label: "application activity",
                login: "app login <profile>",
            },
        })
    }

    fn adapter(&self) -> Result<Adapter<'_>> {
        if self.policy.collector_spec_sha256.is_some() {
            return Err(crate::apps::collector::PIN_REQUIRED.into());
        }
        Ok(Adapter::for_policy(
            &self.profile.application,
            self.account,
            self.policy,
        )?)
    }

    pub(super) fn forget(&self, ui: &mut Terminal<'_>) -> Result<()> {
        self.credential.forget(ui)
    }

    pub(super) fn login(&self, ui: &mut Terminal<'_>) -> Result<()> {
        self.adapter()?;
        self.credential.save(
            ui,
            "Token stored, not verified. Only an explicit fetch connects.",
        )
    }

    pub(super) fn fetch(
        &self,
        ui: &mut Terminal<'_>,
        roster: &Path,
        as_of: Date,
        out: Option<&Path>,
    ) -> Result<()> {
        let adapter = self.adapter()?;
        check_date(&adapter, as_of)?;
        if let Some(out) = out {
            if !out.extension().is_some_and(|s| s == "csv") || out.try_exists()? {
                return Err("use a new .csv output path".into());
            }
        }
        let input = fs::read(roster).map_err(|_| "cannot read the trusted roster")?;
        let prepared = adapter.prepare(&self.profile.workspace, self.policy, &input, as_of)?;
        prepared.require_columns(self.profile.ownership_columns())?;
        if let Some(days) = adapter.event_period() {
            super::warn_event_limit(ui, days, self.policy.window_for(adapter.signal()))?;
        }
        let Some(out) = out else {
            writeln!(
                ui.out,
                "{} assignments checked locally. Missing or invalid independent activity on {}.\nNo credential read or vendor contacted. Permissions and roster completeness not verified.",
                prepared.assignments(),
                prepared.missing_activity
            )?;
            return Ok(());
        };
        let token = self.credential.read()?;
        let csv = prepared.enrich(&crate::http::agent(), &token)?;
        write_private_file(out, "enriched roster", |mut f| {
            f.write_all(&csv)?;
            f.sync_all()?;
            Ok(())
        })?;
        writeln!(
            ui.out,
            "Private CSV saved. Run `seatwise audit --app {} <CSV> --as-of {as_of}`. No licenses changed.",
            self.key
        )?;
        Ok(())
    }

    pub(super) fn guided(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let app = self.profile.validate()?;
        ui.step(&format!(
            "{} / {} / account {}",
            app.name, self.profile.workspace, self.account
        ))?;
        let adapter = self.adapter();
        match &adapter {
            Ok(_) => {
                writeln!(
                    ui.out,
                    "Experimental. {}\nRequired access: {}",
                    app.activity,
                    app.capabilities(&self.policy.plan)
                        .read_access
                        .ok_or("missing reader permission guidance")?
                )?;
                writeln!(
                    ui.out,
                    "1  Store or replace a token locally (hidden input)\n2  Fetch activity from the vendor"
                )?;
            }
            Err(reason) => writeln!(ui.out, "Reader unavailable: {reason}")?,
        }
        writeln!(ui.out, "3  Forget the local token")?;
        if adapter.is_ok() {
            writeln!(ui.out, "4  Check a roster offline without a token")?;
        }
        match ui
            .prompt("Choose a reader operation (Enter to cancel):")?
            .as_str()
        {
            "" => Ok(()),
            "1" if adapter.is_ok() => self.login(ui),
            choice @ ("2" | "4") if adapter.is_ok() => {
                let adapter = adapter?;
                let sources = self.profile.sources()?;
                let source = sources
                    .iter()
                    .find(|s| s.kind == SourceKind::Api)
                    .ok_or("reader not available for this profile")?;
                super::show_source(ui, source)?;
                let roster = ui.prompt("Trusted roster CSV (Enter to cancel):")?;
                if roster.is_empty() {
                    return Ok(());
                }
                let as_of = parse_date(&ui.prompt(match source.date {
                    EvidenceDate::CompletedDay => "Completed UTC inventory day (YYYY-MM-DD):",
                    EvidenceDate::Yesterday => "Yesterday's UTC inventory date (YYYY-MM-DD):",
                    EvidenceDate::Refresh => "UTC Graph refresh and inventory date (YYYY-MM-DD):",
                    _ => "Today's UTC inventory date (YYYY-MM-DD):",
                })?)?;
                if choice == "4" {
                    return self.fetch(ui, Path::new(&roster), as_of, None);
                }
                check_date(&adapter, as_of)?;
                let out = ui.prompt("New private CSV path (Enter to cancel):")?;
                if out.is_empty() {
                    return Ok(());
                }
                writeln!(
                    ui.out,
                    "This reads the saved OS credential and may retrieve activity for the whole account. Your roster stays local. No licenses change."
                )?;
                if !ui.confirm(
                    &format!("Fetch from {} for account {} now?", app.name, self.account),
                    false,
                )? {
                    writeln!(ui.out, "Cancelled. No credential read or vendor contacted.")?;
                    return Ok(());
                }
                self.fetch(ui, Path::new(&roster), as_of, Some(Path::new(&out)))
            }
            "3" => self.forget(ui),
            _ => Err("choose an available reader operation".into()),
        }
    }
}

fn check_date(adapter: &Adapter<'_>, as_of: Date) -> Result<()> {
    let now = today();
    match adapter.evidence_date() {
        EvidenceDate::Yesterday if now.yesterday()? == as_of => Ok(()),
        EvidenceDate::Yesterday => Err("use yesterday's UTC inventory date for this reader".into()),
        EvidenceDate::CompletedDay if as_of >= now => {
            Err("use a completed UTC inventory day for Gong".into())
        }
        EvidenceDate::CompletedDay => Ok(()),
        EvidenceDate::Refresh if as_of <= now => Ok(()),
        _ if as_of != now => Err(
            "use today's UTC inventory date or the actual Microsoft 365 Copilot refresh date"
                .into(),
        ),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guided_reader_checks_scope_and_requires_an_explicit_fetch() {
        let guided = |plan: &str, answers: &str| {
            let profile = super::super::parse_profile(
                "chat",
                &format!(
                    "version=1\napplication='slack'\nworkspace='west'\naccount='T1'\n\
                     [policy]\nplan='{plan}'\nsignals=['last_access','last_active']"
                ),
            )
            .unwrap();
            let mut output = Vec::new();
            Reader::new("chat", &profile)
                .unwrap()
                .guided(&mut Terminal {
                    input: Some(&mut answers.as_bytes()),
                    out: &mut output,
                    color: false,
                })
                .unwrap();
            String::from_utf8(output).unwrap()
        };
        let blocked = guided("free", "\n");
        assert!(blocked.contains("Reader unavailable") && !blocked.contains("Fetch activity"));
        assert!(blocked.contains("Forget the local token"));
        let cancelled = guided("pro", &format!("2\nabsent.csv\n{}\nnew.csv\n\n", today()));
        assert!(cancelled.contains("admin user token") && cancelled.contains("Omit last_access"));
        assert!(cancelled.contains("Fetch from Slack for account T1 now? [y/N]"));
        assert!(cancelled.contains("Cancelled. No credential read or vendor contacted."));
    }
}
