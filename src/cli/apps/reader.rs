use std::io::Write;
use std::path::Path;

use jiff::civil::Date;
use sha2::{Digest, Sha256};

use super::{
    Policy, Population, Profile, Result, Terminal, check_collection_profile, portfolio::delivery,
    prompt_evidence_date, prompt_file, prompt_inventory_output, write_private_file,
};
use crate::apps::usage::Adapter;
use crate::apps::{EvidenceDate, NativeReport, Source, SourceKind};
use crate::cli::credential::Credential;
use crate::cli::managed::read_evidence;
use crate::people::today;

const SUMMARY_CHANGED: &str = "portfolio summary changed during fetch; review the reference again";

pub(super) enum Destination<'a> {
    Check(&'a Population),
    Audit,
    FirstInventory,
    Inbox(&'a Population),
    File(&'a Path),
}

#[derive(Clone, Copy)]
pub(super) enum Report<'a> {
    Require(&'a Path, u32),
    GoogleLicenses {
        path: &'a Path,
        period: u32,
        guided: bool,
    },
}

fn inventory_kind(reference: Option<Report<'_>>) -> SourceKind {
    match reference {
        Some(Report::GoogleLicenses { .. }) => SourceKind::Native(NativeReport::GoogleWorkspace),
        Some(Report::Require(..)) | None => SourceKind::Api,
    }
}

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
        let mut credential_account =
            format!("{}:{}:{account}", profile.application, profile.workspace);
        if profile.application == "salesforce" {
            let domain = profile.salesforce_domain.as_ref().ok_or(
                "set a verified production Salesforce My Domain with app edit setting 20 first",
            )?;
            credential_account.push(':');
            credential_account.push_str(&domain.host());
        }
        Ok(Self {
            key,
            profile,
            account,
            policy,
            credential: Credential {
                service: "seatwise.app.activity",
                account: credential_account,
                label: match profile.application.as_str() {
                    "claude" => "Claude Enterprise read:analytics only (claude.ai, not Console)",
                    "clickup" => "ClickUp OAuth access",
                    "zendesk" => "Zendesk users:read OAuth access",
                    "salesforce" => "Salesforce OAuth access",
                    _ => "application activity",
                },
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
        destination: Destination<'_>,
        reference: Option<Report<'_>>,
    ) -> Result<()> {
        self.fetch_with(ui, roster, as_of, destination, reference, || {
            Ok((crate::http::agent(), self.credential.read()?))
        })
    }

    fn fetch_with(
        &self,
        ui: &mut Terminal<'_>,
        roster: &Path,
        as_of: Date,
        destination: Destination<'_>,
        reference: Option<Report<'_>>,
        connect: impl FnOnce() -> Result<(ureq::Agent, zeroize::Zeroizing<String>)>,
    ) -> Result<()> {
        let adapter = self.adapter()?;
        check_date(&adapter, as_of)?;
        let kind = inventory_kind(reference);
        let mut sources = vec![roster];
        if let Some(Report::Require(path, _) | Report::GoogleLicenses { path, .. }) = reference {
            sources.push(path);
        }
        let check_source = |coverage: &super::portfolio::Coverage| -> Result<()> {
            if let Some(required) = coverage
                .subscriptions
                .required_import(self.profile.scope())?
            {
                if kind != SourceKind::Native(required) {
                    return Err(format!(
                        "multiple editions require a {} inventory; see `seatwise app list --setup`",
                        required.key()
                    )
                    .into());
                }
            }
            Ok(())
        };
        let (inbox, population, baseline) = match destination {
            Destination::Inbox(population) => {
                let entries = super::profiles()?;
                let (current, inbox, mut coverage) =
                    delivery::destination(self.key, as_of, &sources, &entries)?;
                check_collection_profile(Some(self.profile), current)?;
                coverage.check_subscription(current, current.account.as_deref())?;
                check_source(&coverage)?;
                let baseline = population.reference(&entries, Some((&inbox, as_of)))?;
                (Some(inbox), population, baseline)
            }
            Destination::File(out) => {
                if !out.extension().is_some_and(|s| s == "csv") || out.try_exists()? {
                    return Err("use a new .csv output path".into());
                }
                delivery::check_export(out)?;
                (None, &Population::NONE, None)
            }
            Destination::FirstInventory => {
                let (_, coverage) =
                    super::wizard::first_inventory_target(self.key, self.profile, as_of)?;
                check_source(&coverage)?;
                (None, &Population::NONE, None)
            }
            Destination::Check(population) => (
                None,
                population,
                population.preflight_reference(self.key, self.profile)?,
            ),
            Destination::Audit => (None, &Population::NONE, None),
        };
        let read_roster = || read_evidence(roster, "trusted roster");
        let input = read_roster()?;
        let (mut prepared, pin) = adapter.prepare_checked(
            &self.profile.workspace,
            self.policy,
            &input,
            as_of,
            |rows| match destination {
                Destination::Check(_) | Destination::Inbox(_) => {
                    population.check_mapped(self.profile, rows, baseline.as_ref())
                }
                _ => Ok(None),
            },
        )?;
        let baseline_digest = baseline.map(|r| r.digest);
        prepared.require_columns(self.profile.ownership_columns())?;
        let read_report = |path: &Path| read_evidence(path, "required native report");
        let mut lookup = None;
        let checked = match reference {
            Some(Report::Require(path, days)) => {
                let report = read_report(path)?;
                prepared.require_report(self.profile, &report, days)?;
                Some((path, Sha256::digest(&report)))
            }
            Some(Report::GoogleLicenses {
                path,
                period,
                guided,
            }) => {
                let report = read_report(path)?;
                lookup = Some(prepared.google_licenses(self.profile, &report, period)?);
                if guided || matches!(destination, Destination::Check(_)) {
                    writeln!(
                        ui.out,
                        "Workspace license pages match the roster. Live collection sends each Directory ID to Google. GET requests: {}. Licensing data stays local. No licenses change.",
                        prepared.assignments()
                    )?;
                }
                if guided
                    && !matches!(destination, Destination::Check(_))
                    && !ui.confirm(
                        &format!(
                            "Use the saved read-only Directory token for {} now?",
                            self.account
                        ),
                        false,
                    )?
                {
                    writeln!(ui.out, "Cancelled. No credential read or vendor contacted.")?;
                    return Ok(());
                }
                Some((path, Sha256::digest(&report)))
            }
            None => None,
        };
        if let Some(days) = adapter.event_period() {
            super::warn_event_limit(ui, days, self.policy.window_for(adapter.signal()))?;
        }
        if matches!(destination, Destination::Check(_)) {
            population.display(ui, pin.as_deref())?;
            if matches!(adapter, Adapter::Claude(_)) {
                writeln!(
                    ui.out,
                    "Live fetch requires a dedicated read:analytics key, 180 completed UTC days of organization-wide Claude Analytics and a matching organization ID on every page. The roster stays local."
                )?;
            } else if matches!(adapter, Adapter::Clickup(_)) {
                writeln!(
                    ui.out,
                    "ClickUp fetch requires {} read requests: two seat counts and one per member. Each member ID is sent to ClickUp.",
                    prepared.assignments() + 2
                )?;
            } else if matches!(adapter, Adapter::Zendesk(_)) {
                writeln!(
                    ui.out,
                    "Live fetch sends paid agent IDs to Zendesk in batches of up to 100. GET requests: {}. Agent work stays local.",
                    prepared.zendesk_requests()
                )?;
            }
            if matches!(reference, Some(Report::Require(..))) {
                writeln!(
                    ui.out,
                    "Native report checked against the roster. Live activity not compared."
                )?;
            }
            writeln!(
                ui.out,
                "{} assignments checked locally. Missing or invalid independent activity on {}.\nNo credential read or vendor contacted. Permissions and roster completeness not verified.",
                prepared.assignments(),
                prepared.missing_activity
            )?;
            return Ok(());
        }
        // A paginated read can outlive the original profile, roster or UTC day.
        let recheck = |current: &Profile| -> Result<()> {
            check_collection_profile(Some(self.profile), current)?;
            if read_roster()? != input {
                return Err("roster changed during fetch; review the source again".into());
            }
            if let Some((path, digest)) = checked {
                if Sha256::digest(read_report(path)?) != digest {
                    return Err(
                        "native report changed during fetch; review the source again".into(),
                    );
                }
            }
            check_date(&adapter, as_of)
        };
        let sends_ids =
            lookup.is_some() || matches!(adapter, Adapter::Zendesk(_) | Adapter::Clickup(_));
        let before_sending_ids = || -> Result<()> {
            recheck(&super::load(self.key)?)?;
            if let (Some(inbox), Some(expected)) = (&inbox, baseline_digest) {
                let current = population.reference(&super::profiles()?, Some((inbox, as_of)))?;
                if current.map(|r| r.digest) != Some(expected) {
                    return Err(SUMMARY_CHANGED.into());
                }
            }
            Ok(())
        };
        if sends_ids {
            before_sending_ids()?;
        }
        let (agent, token) = connect()?;
        if sends_ids {
            before_sending_ids()?;
        }
        let csv = if let Some(lookup) = lookup {
            lookup.fetch(&agent, &token)?
        } else {
            prepared.enrich_from(&agent, &token, self.profile.salesforce_domain.as_ref())?
        };
        if let Some(expected) = inbox {
            let message = delivery::publish(
                self.key,
                as_of,
                &sources,
                population,
                |current, inbox, digest| {
                    if expected != inbox {
                        return Err("inbox changed during fetch; review the source again".into());
                    }
                    if digest != baseline_digest {
                        return Err(SUMMARY_CHANGED.into());
                    }
                    recheck(current)?;
                    Ok(csv)
                },
            )?;
            writeln!(ui.out, "{message}")?;
            return Ok(());
        }
        recheck(&super::load(self.key).map_err(|_| "cannot recheck profile after fetch")?)?;
        if matches!(destination, Destination::FirstInventory) {
            let message =
                super::wizard::first_inventory(ui, self.key, self.profile, &csv, as_of, || {
                    recheck(&super::load(self.key)?)
                })?;
            writeln!(ui.out, "{message}")?;
            return Ok(());
        }
        let Destination::File(out) = destination else {
            let message = super::audit_joined(ui, self.profile, &csv, as_of)?;
            writeln!(ui.out, "{message}")?;
            return Ok(());
        };
        self.profile.check_import(&csv, as_of)?;
        delivery::check_export(out)?;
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

    pub(super) fn guided(
        &self,
        ui: &mut Terminal<'_>,
        edition: super::EditionRequirement,
    ) -> Result<()> {
        let app = self.profile.validate()?;
        ui.step(&format!(
            "{} / {} / account {}",
            app.name, self.profile.workspace, self.account
        ))?;
        if let Some(domain) = &self.profile.salesforce_domain {
            writeln!(
                ui.out,
                "Production Salesforce host: {}. Verify this host and organization before continuing.",
                domain.host()
            )?;
        }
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
        let sources = if adapter.is_ok() {
            writeln!(ui.out, "4  Check a roster offline without a token")?;
            self.profile.sources()?
        } else {
            Vec::new()
        };
        let native = Source::reader_reference(&sources);
        let google_licenses =
            native.is_some_and(|s| s.kind == SourceKind::Native(NativeReport::GoogleWorkspace));
        if let Some(source) = native {
            writeln!(
                ui.out,
                "5  Check a roster and {} report offline\n6  Fetch from the vendor and require agreement with a report",
                super::roster_key(source.kind)
            )?;
            if google_licenses {
                writeln!(
                    ui.out,
                    "7  Check local Workspace Licensing pages and roster offline\n8  Read each licensed Directory ID from Google for a native edition CSV"
                )?;
                if matches!(edition, Ok(Some(_))) {
                    writeln!(
                        ui.out,
                        "Only option 8 collects an inventory for combined audits. Options 2 and 6 supply login activity only."
                    )?;
                }
            }
        }
        let operation = loop {
            let choice = ui.prompt("Choose a reader operation (Enter to cancel):")?;
            match choice.as_str() {
                "" => return Ok(()),
                "1" if adapter.is_ok() => return self.login(ui),
                "3" => return self.forget(ui),
                "2" | "4" if adapter.is_ok() => break choice,
                "5" | "6" if native.is_some() => break choice,
                "7" | "8" if google_licenses => break choice,
                _ => writeln!(ui.out, "Choose a listed reader operation or press Enter.")?,
            }
        };
        let choice = operation.as_str();
        let adapter = adapter?;
        let source = sources
            .iter()
            .find(|s| s.kind == SourceKind::Api)
            .ok_or("reader not available for this profile")?;
        let google = matches!(choice, "7" | "8");
        let required = if matches!(choice, "5" | "6") || google {
            let native = native.ok_or("no comparable native report for this profile")?;
            let prompt = if google {
                super::show_source(ui, native)?;
                "Workspace Licensing JSON without users or events (Enter to cancel):"
            } else {
                super::discovery::show_reader_reference(ui, native)?;
                "Native report path (Enter to cancel):"
            };
            let Some(path) = prompt_file(ui, prompt, None)? else {
                return Ok(());
            };
            let Some(days) = super::discovery::prompt_reader_period(
                ui,
                "Actual report coverage in days (Enter to cancel):",
                native,
            )?
            else {
                return Ok(());
            };
            Some((path, days))
        } else {
            super::show_source(ui, source)?;
            None
        };
        let reference = required.as_ref().map(|(path, days)| {
            if google {
                Report::GoogleLicenses {
                    path,
                    period: *days,
                    guided: true,
                }
            } else {
                Report::Require(path, *days)
            }
        });
        let Some(roster) = prompt_file(ui, "Trusted roster CSV (Enter to cancel):", None)? else {
            return Ok(());
        };
        let label = match source.date {
            EvidenceDate::CompletedDay => "Completed UTC inventory day",
            EvidenceDate::Yesterday => "Yesterday's UTC inventory date",
            EvidenceDate::Refresh => "UTC Graph refresh and inventory date",
            _ => "Today's UTC inventory date",
        };
        let as_of = loop {
            let Some(day) = prompt_evidence_date(ui, source.date, label)? else {
                return Ok(());
            };
            if let Err(reason) = check_date(&adapter, day) {
                writeln!(ui.out, "{reason}.")?;
                continue;
            }
            break day;
        };
        if matches!(choice, "4" | "5" | "7") {
            return self.fetch(
                ui,
                &roster,
                as_of,
                Destination::Check(&Population::NONE),
                reference,
            );
        }
        let Some(out) = prompt_inventory_output(
            ui,
            self.profile,
            as_of,
            false,
            inventory_kind(reference),
            edition,
        )?
        else {
            return Ok(());
        };
        let population;
        let destination = match out.as_str() {
            ":audit" => Destination::Audit,
            ":use" => Destination::FirstInventory,
            ":deliver" | ":counts" | ":roster" | ":both" => {
                let Some(checks) = Population::prompt(ui, &out)? else {
                    return Ok(());
                };
                population = checks;
                if population.capture_only() {
                    return self.fetch(
                        ui,
                        &roster,
                        as_of,
                        Destination::Check(&population),
                        reference,
                    );
                }
                writeln!(
                    ui.out,
                    "This will publish the complete private inventory to the saved inbox for scheduled audits."
                )?;
                Destination::Inbox(&population)
            }
            path => Destination::File(Path::new(path)),
        };
        if google {
            return self.fetch(ui, &roster, as_of, destination, reference);
        }
        if matches!(adapter, Adapter::Claude(_)) {
            writeln!(
                ui.out,
                "This uses the saved read:analytics key to read 180 days of activity for the entire Claude organization. The roster stays local. No licenses change."
            )?;
        } else if matches!(adapter, Adapter::Clickup(_)) {
            writeln!(
                ui.out,
                "This uses the saved OAuth token to read seat counts and sends each member ID to ClickUp. No licenses change."
            )?;
        } else if matches!(adapter, Adapter::Zendesk(_)) {
            writeln!(
                ui.out,
                "This uses the saved OAuth token to send paid agent IDs to {}.zendesk.com in batches of up to 100. Agent work stays local. No licenses change.",
                self.account
            )?;
        } else if matches!(adapter, Adapter::Salesforce(_)) {
            writeln!(
                ui.out,
                "This uses the saved OAuth token to read the organization, all base license counts and all active users. Your roster stays local. No licenses change."
            )?;
        } else {
            writeln!(
                ui.out,
                "This reads the saved OS credential and may retrieve activity for the whole account. Your roster stays local. No licenses change."
            )?;
        }
        let action = if matches!(destination, Destination::Inbox(_)) {
            "and deliver to the saved inbox now?"
        } else {
            "now?"
        };
        if !ui.confirm(
            &format!(
                "Fetch from {} for account {} {action}",
                app.name, self.account
            ),
            false,
        )? {
            writeln!(ui.out, "Cancelled. No credential read or vendor contacted.")?;
            return Ok(());
        }
        check_collection_profile(Some(self.profile), &super::load(self.key)?)?;
        self.fetch(ui, &roster, as_of, destination, reference)
    }
}

fn check_date(adapter: &Adapter<'_>, as_of: Date) -> Result<()> {
    if matches!(adapter, Adapter::Claude(_)) {
        return Ok(NativeReport::Claude.check_window(as_of, crate::apps::usage::CLAUDE_DAYS)?);
    }
    let rule = adapter.evidence_date();
    if rule.allows_collection(as_of, today()) {
        return Ok(());
    }
    match rule {
        EvidenceDate::Yesterday => Err("use yesterday's UTC inventory date for this reader".into()),
        EvidenceDate::CompletedDay => Err("use a completed UTC inventory day for Gong".into()),
        _ => Err(
            "use today's UTC inventory date or the actual Microsoft 365 Copilot refresh date"
                .into(),
        ),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::fs;

    const INBOX: Destination<'static> = Destination::Inbox(&Population::NONE);
    const CHECK: Destination<'static> = Destination::Check(&Population::NONE);

    fn save_summary(path: &Path) -> String {
        use super::super::{ReportDetails, portfolio};
        let mut ui = Terminal {
            input: None,
            out: &mut Vec::new(),
            color: false,
        };
        assert_eq!(
            portfolio::run(&mut ui, &[], None, None, Some(path), ReportDetails::Summary).unwrap(),
            std::process::ExitCode::SUCCESS
        );
        fs::read_to_string(path).unwrap()
    }

    fn population(choice: &str, answers: &str) -> Population {
        let mut input = answers.as_bytes();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut Vec::new(),
            color: false,
        };
        Population::prompt(&mut ui, choice).unwrap().unwrap()
    }

    #[test]
    fn guided_reader_checks_scope_and_requires_an_explicit_fetch() {
        let guided = |plan: &str, answers: &str| {
            let profile = super::super::parse_profile(
                "chat",
                &format!(
                    "version=1\napplication='slack'\nworkspace='west'\naccount='T1'\ninbox='incoming'\n\
                     [policy]\nplan='{plan}'\nsignals=['last_access','last_active']"
                ),
            )
            .unwrap();
            let mut output = Vec::new();
            Reader::new("chat", &profile)
                .unwrap()
                .guided(
                    &mut Terminal {
                        input: Some(&mut answers.as_bytes()),
                        out: &mut output,
                        color: false,
                    },
                    Ok(None),
                )
                .unwrap();
            String::from_utf8(output).unwrap()
        };
        let blocked = guided("free", "\n");
        assert!(blocked.contains("Reader unavailable") && !blocked.contains("Fetch activity"));
        assert!(blocked.contains("Forget the local token"));
        let roster = "examples/connector.roster.csv";
        let cancelled = guided(
            "pro",
            &format!(
                "6\n8\n2\nabsent.csv\nexamples\n{roster}\nbad\n{}\n{}\n{roster}\nnew.csv\n\n",
                today().yesterday().unwrap(),
                today()
            ),
        );
        assert_eq!(
            cancelled
                .matches("Choose a listed reader operation")
                .count(),
            2
        );
        assert!(cancelled.contains("File not found") && !cancelled.contains("absent.csv"));
        assert!(cancelled.contains("requires today's UTC roster"));
        assert!(cancelled.contains("Existing files won't be replaced"));
        assert!(!cancelled.contains("require agreement"));
        assert!(cancelled.contains("admin user token") && cancelled.contains("Omit last_access"));
        assert!(cancelled.contains("Fetch from Slack for account T1 now? [y/N]"));
        assert!(cancelled.contains("Cancelled. No credential read or vendor contacted."));
        let cancelled = guided("pro", &format!("2\n{roster}\n{}\n:audit\n\n", today()));
        assert!(cancelled.contains("Fetch from Slack for account T1 now? [y/N]"));
        assert!(cancelled.contains("Cancelled. No credential read or vendor contacted."));
        let cancelled = guided("pro", &format!("2\n{roster}\n{}\n:deliver\n\n", today()));
        assert!(cancelled.contains("and deliver to the saved inbox now? [y/N]"));
        assert!(cancelled.contains("Cancelled. No credential read or vendor contacted."));
        for answers in [
            "2\nabsent.csv\n\n".to_owned(),
            format!("2\n{roster}\nbad\n\n"),
            format!("2\n{roster}\n{}\n:check\n\n", today()),
        ] {
            assert!(!guided("pro", &answers).contains("Fetch from Slack"));
        }
    }

    #[test]
    fn guided_reader_retries_yesterday_and_excludes_stale_inbox_delivery() {
        let profile = Profile::parse(
            "chat",
            "version=1\napplication='slack'\nworkspace='chat'\naccount='E77'\ninbox='incoming'\n\
             [policy]\nplan='enterprise-plus'\ncoverage_days=90\nlicenses.seat.inactive='review'\n\
             signals=['last_read_or_post','last_other_use']",
        )
        .unwrap();
        let day = today();
        let yesterday = day.yesterday().unwrap();
        let old = yesterday.yesterday().unwrap();
        let answers = format!(
            "2\nexamples/connector.roster.csv\n{day}\n{old}\n{yesterday}\n:deliver\n\n:deliver\n:audit\n"
        );
        let mut input = answers.as_bytes();
        let mut screen = Vec::new();
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut screen,
            color: false,
        };
        Reader::new("chat", &profile)
            .unwrap()
            .guided(&mut ui, Ok(None))
            .unwrap();
        assert_eq!(
            prompt_inventory_output(&mut ui, &profile, old, false, SourceKind::Api, Ok(None))
                .unwrap()
                .as_deref(),
            Some(":audit")
        );
        assert!(input.is_empty());
        let screen = String::from_utf8(screen).unwrap();
        assert_eq!(screen.matches("requires yesterday's UTC roster").count(), 2);
        assert!(screen.contains("and deliver to the saved inbox now? [y/N]"));
        assert!(screen.contains("Cancelled. No credential read or vendor contacted."));
        assert!(screen.contains("Inbox delivery requires") && screen.contains("isn't available"));
    }

    #[test]
    fn salesforce_binds_the_credential_to_the_explicit_production_host() {
        let config = "version=1\napplication='salesforce'\nworkspace='desk'\naccount='00D000000000001EAA'\n\
            salesforce_domain='example-crm'\n[policy]\nplan='enterprise'\ncoverage_days=90\n\
            signals=['last_login','last_active']\nlicenses.salesforce.inactive='review'";
        let profile = Profile::parse("crm", config).unwrap();
        let reader = Reader::new("crm", &profile).unwrap();
        let other = Profile::parse("crm", &config.replace("example-crm", "another")).unwrap();
        let other = Reader::new("crm", &other).unwrap();
        assert_ne!(reader.credential.account, other.credential.account);
        assert!(
            reader
                .credential
                .account
                .ends_with(":00D000000000001EAA:example-crm.my.salesforce.com")
        );
        for invalid in [
            "",
            "UPPER",
            "a.b",
            "company--test",
            "-x",
            "x-",
            "x:443",
            "x@y",
            "https://example.com",
            "a/",
            "a?b",
            "a#b",
            "a%2eb",
            &"x".repeat(35),
        ] {
            assert!(Profile::parse("crm", &config.replace("example-crm", invalid)).is_err());
        }
        let answers = format!(
            "2\nexamples/connector.roster.csv\n{}\n:deliver\n:audit\n\n",
            today()
        );
        let mut screen = Vec::new();
        let mut input = answers.as_bytes();
        reader
            .guided(
                &mut Terminal {
                    input: Some(&mut input),
                    out: &mut screen,
                    color: false,
                },
                Ok(None),
            )
            .unwrap();
        let screen = String::from_utf8(screen).unwrap();
        assert!(screen.contains("example-crm.my.salesforce.com"));
        assert!(!screen.contains(":deliver") && screen.contains("isn't available"));
        assert!(screen.contains("Cancelled. No credential read or vendor contacted."));
    }

    const COPILOT: &str = "version=1\napplication='github-copilot'\nworkspace='dev'\naccount='sample-org'\n\
         [policy]\nplan='business'\ndays=60\ncoverage_days=90\n\
         signals=['last_copilot_activity','last_active']\nlicenses.copilot.inactive='remove_addon'";
    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,last_active\n\
                          sample-org,42,kit@example.com,copilot,false,2025-01-01,2025-01-02\n";

    #[test]
    fn guided_report_check_requires_separate_consent_to_contact_the_vendor() {
        let profile = super::super::parse_profile("dev", COPILOT).unwrap();
        let reader = Reader::new("dev", &profile).unwrap();
        let answers = format!(
            "6\nmissing.csv\nexamples/connector.signals.csv\nbad\n90\nexamples/connector.roster.csv\n{}\n:audit\n\n",
            today()
        );
        for input in ["5\n\n", "6\nexamples/connector.signals.csv\n\n", &answers] {
            let mut output = Vec::new();
            reader
                .guided(
                    &mut Terminal {
                        input: Some(&mut input.as_bytes()),
                        out: &mut output,
                        color: false,
                    },
                    Ok(None),
                )
                .unwrap();
            let screen = String::from_utf8(output).unwrap();
            assert!(screen.contains("Every pending_cancellation must be false."));
            assert_eq!(
                screen.contains("Cancelled. No credential read"),
                input == answers
            );
        }
    }

    fn copilot_read(
        day: Date,
        requests: &crate::figma::mock::Requests,
    ) -> Result<(ureq::Agent, zeroize::Zeroizing<String>)> {
        use crate::figma::mock::{agent, response};
        use serde_json::json;

        let reply = response(
            200,
            json!({
                "total_seats":1,
                "seats":[{"assignee":{"id":42},"last_activity_at":format!("{day}T00:00:00Z")}]
            }),
        );
        Ok((
            agent("api.github.com", "Bearer sample", [reply], requests),
            zeroize::Zeroizing::new("sample".into()),
        ))
    }

    #[test]
    fn reader_preflight_checks_the_roster_without_connecting_and_only_displays_totals() {
        let profile = super::super::parse_profile("dev", COPILOT).unwrap();
        let reader = Reader::new("dev", &profile).unwrap();
        let dir = std::env::temp_dir().join(format!("seatwise-fetch-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let roster = dir.join("roster.csv");
        let day = today();
        let mut screen = Vec::new();
        let mut terminal_input = std::io::empty();
        let mut ui = Terminal {
            input: Some(&mut terminal_input),
            out: &mut screen,
            color: false,
        };
        fs::File::create(&roster)
            .unwrap()
            .set_len(64 * 1024 * 1024 + 1)
            .unwrap();
        let err = reader
            .fetch_with(&mut ui, &roster, day, Destination::Audit, None, || {
                panic!("oversized roster opened credentials")
            })
            .unwrap_err();
        assert!(err.to_string().contains("64 MiB"), "{err}");
        fs::write(&roster, ROSTER.replace("sample-org", "other-org")).unwrap();
        let err = reader
            .fetch_with(&mut ui, &roster, day, Destination::Audit, None, || {
                panic!("invalid roster opened credentials")
            })
            .unwrap_err();
        assert!(err.to_string().contains("account does not match"));
        fs::write(&roster, ROSTER).unwrap();
        reader
            .fetch_with(&mut ui, &roster, day, CHECK, None, || {
                panic!("offline check opened credentials")
            })
            .unwrap();
        let text = String::from_utf8(screen).unwrap();
        assert!(text.contains("No credential read or vendor contacted."));
        assert!(
            !text.contains('@') && !text.contains("sample-org") && !text.contains("2025-01-02")
        );
        assert_eq!(fs::read_to_string(&roster).unwrap(), ROSTER);
        fs::remove_file(roster).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    pub(in crate::cli::apps) fn reader_workspace(label: &str, run: fn()) {
        // Run the real workspace loader without changing the other tests' working directory.
        const CHILD: &str = "SEATWISE_TEST_READER_DELIVERY";
        if std::env::var_os(CHILD).is_some() {
            return run();
        }
        let dir = std::env::temp_dir().join(format!("seatwise-{label}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let result = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--nocapture",
            ])
            .env(CHILD, "1")
            .current_dir(&dir)
            .output()
            .unwrap();
        let delivered = dir
            .join("incoming")
            .read_dir()
            .is_ok_and(|mut d| d.next().is_some());
        fs::remove_dir_all(dir).unwrap();
        assert!(
            result.status.success() && delivered,
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    #[test]
    fn required_report_blocks_disagreement_before_any_reader_output() {
        reader_workspace("reader-report", || {
            use crate::figma::mock::{Requests, agent, response};
            use serde_json::json;

            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write(
                "seatwise.d/dev.toml",
                format!("inbox='incoming'\n{COPILOT}"),
            )
            .unwrap();
            let day = today();
            let profile = super::super::load("dev").unwrap();
            let reader = Reader::new("dev", &profile).unwrap();
            let roster = Path::new("billed.csv");
            let path = Path::new("activity.csv");
            let out = Path::new("checked.csv");
            let input = ROSTER
                .replace(
                    "last_active\n",
                    "last_active,github_login,pending_cancellation\n",
                )
                .replace("2025-01-02\n", "2025-01-02,sample-kit,false\n")
                .replace("copilot,false", "copilot,true");
            let report = format!(
                "report_time,login,last_authenticated_at,last_activity_at,last_surface_used\n\
                {day}T00:00:00Z,sample-kit,,{day}T00:00:00Z,IDE\n"
            );
            fs::write(roster, &input).unwrap();
            fs::write(path, report.replace("sample-kit", "wrong")).unwrap();
            let reference = Some(Report::Require(path, 90));
            let mut screen = Vec::new();
            let mut ui = Terminal {
                input: None,
                out: &mut screen,
                color: false,
            };
            let err = reader
                .fetch_with(&mut ui, roster, day, INBOX, reference, || {
                    panic!("invalid report opened credentials")
                })
                .unwrap_err();
            assert!(err.to_string().contains("GitHub login"), "{err}");
            fs::write(path, &report).unwrap();
            let requests = Requests::default();
            let seat = json!({"assignee":{"id":42,"login":"SAMPLE-KIT"},
                "last_activity_at":format!("{day}T00:00:00Z"),"pending_cancellation_date":null});
            let read = |record| {
                let reply = response(200, json!({"total_seats":1,"seats":[record]}));
                Ok((
                    agent("api.github.com", "Bearer sample", [reply], &requests),
                    zeroize::Zeroizing::new("sample".into()),
                ))
            };
            for destination in [Destination::Audit, Destination::File(out), INBOX] {
                let mut changed = seat.clone();
                changed["last_activity_at"] = json!(null);
                let err = reader
                    .fetch_with(&mut ui, roster, day, destination, reference, || {
                        read(changed)
                    })
                    .unwrap_err();
                assert!(err.to_string().contains("disagree"), "{err}");
            }
            for field in ["login", "pending", "unknown"] {
                let mut changed = seat.clone();
                match field {
                    "login" => changed["assignee"]["login"] = json!("sample-other"),
                    "pending" => changed["pending_cancellation_date"] = json!("2030-01-01"),
                    _ => {
                        changed
                            .as_object_mut()
                            .unwrap()
                            .remove("pending_cancellation_date");
                    }
                }
                let err = reader
                    .fetch_with(&mut ui, roster, day, INBOX, reference, || read(changed))
                    .unwrap_err();
                assert!(err.to_string().contains("Copilot logins"), "{err}");
            }
            for destination in [Destination::Audit, Destination::File(out), INBOX] {
                let err = reader
                    .fetch_with(&mut ui, roster, day, destination, reference, || {
                        fs::write(path, format!("{report}\n"))?;
                        read(seat.clone())
                    })
                    .unwrap_err();
                assert!(err.to_string().contains("report changed"), "{err}");
                fs::write(path, &report).unwrap();
            }
            assert!(!out.exists() && fs::read_dir("incoming").unwrap().next().is_none());
            reader
                .fetch_with(&mut ui, roster, day, INBOX, reference, || read(seat))
                .unwrap();
            let saved = fs::read(format!("incoming/people-{day}.csv")).unwrap();
            assert!(
                profile
                    .compare_reader(input.as_bytes(), report.as_bytes(), &saved, day, Some(90))
                    .unwrap()
                    .matches()
            );
            let text = String::from_utf8(screen).unwrap();
            assert!(!text.contains("assignments:"));
            assert!(
                text.contains("1 audited") && !text.contains('@') && !text.contains("sample-kit")
            );
        });
    }

    #[test]
    fn claude_checks_range_and_consent_before_reading_and_rejects_partial_delivery() {
        reader_workspace("claude-reader", || {
            use crate::figma::mock::{Requests, agent, response};
            use serde_json::json;

            let org = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa";
            let day = today().yesterday().unwrap();
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write(
                "seatwise.d/ai.toml",
                format!(
                    "version=1\napplication='claude'\nworkspace='ai'\naccount='{org}'\ninbox='incoming'\n\
                     [policy]\nplan='enterprise-usage'\ncoverage_days=180\nlicenses.seat.inactive='review'\n\
                     signals=['last_claude_activity','last_other_use']"
                ),
            ).unwrap();
            let profile = super::super::load("ai").unwrap();
            let reader = Reader::new("ai", &profile).unwrap();
            let roster = Path::new("paid.csv");
            let input = format!(
                "account,user_id,email,license,protected,assigned_on,snapshot_date,product_scope,member_status,member_role,integration_owner,active_seats,pending_invites,purchased_seats,activity_through,last_other_use\n\
                 {org},user_A,lee@example.com,seat,false,2026-01-01,{day},enterprise-usage,active,user,false,1,1,20,{day},\n"
            );
            fs::write(roster, &input).unwrap();
            let answers =
                format!("6\npaid.csv\n181\n180\npaid.csv\n2026-06-28\n{day}\n:deliver\n\n");
            let mut input_bytes = answers.as_bytes();
            let mut screen = Vec::new();
            let mut ui = Terminal {
                input: Some(&mut input_bytes),
                out: &mut screen,
                color: false,
            };
            reader.guided(&mut ui, Ok(None)).unwrap();
            let offline = || panic!("unexpected credential access");
            reader
                .fetch_with(&mut ui, roster, day, CHECK, None, offline)
                .unwrap();
            for invalid in [
                input.replace("last_other_use", "last_login"),
                input.replace("user_A", "user_"),
                input.replace("active,user", "active,admin"),
            ] {
                fs::write(roster, invalid).unwrap();
                assert!(
                    reader
                        .fetch_with(&mut ui, roster, day, INBOX, None, offline)
                        .is_err()
                );
            }
            fs::write(roster, input).unwrap();
            let requests = Requests::default();
            for complete in [false, true] {
                let result = reader.fetch_with(&mut ui, roster, day, INBOX, None, || {
                    let mut reply = response(200, json!({
                        "data":[{"user":{"type":"user","id":"user_A","email_address":"lee@example.com"},
                        "distinct_user_count":null,"last_activity_date":day.to_string(),"ignored":"raw-metric"}],
                        "next_page":null
                    })).unwrap();
                    if complete {
                        reply.headers_mut().insert("anthropic-organization-id",org.parse().unwrap());
                    }
                    Ok((agent("api.anthropic.com","sample",[Ok(reply)],&requests),zeroize::Zeroizing::new("sample".into())))
                });
                if complete {
                    result.unwrap();
                } else {
                    assert!(result.unwrap_err().to_string().contains("organization ID"));
                    assert!(fs::read_dir("incoming").unwrap().next().is_none());
                }
            }
            let csv = fs::read_to_string(format!("incoming/people-{day}.csv")).unwrap();
            assert!(
                csv.ends_with(&format!(",claude,{day},{day}\n")) && !csv.contains("raw-metric")
            );
            let text = String::from_utf8(screen).unwrap();
            assert!(text.contains("use exactly 180 days") && text.contains("2026-01-01"));
            assert!(text.contains("entire Claude organization") && text.contains("[y/N]"));
            assert!(text.contains("Cancelled. No credential read or vendor contacted."));
            assert!(
                !text.contains('@') && !text.contains("raw-metric") && !text.contains("user_A")
            );
        });
    }

    #[test]
    fn zendesk_discloses_ids_and_rechecks_the_roster_before_delivery() {
        reader_workspace("zendesk-reader", || {
            use crate::figma::mock::{Requests, agent, response};
            use serde_json::json;

            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write(
                "seatwise.d/desk.toml",
                "version=1\napplication='zendesk'\nworkspace='desk'\naccount='example'\ninbox='incoming'\n\
                 [policy]\nplan='support'\ncoverage_days=120\nlicenses.agent.inactive='review'\n\
                 signals=['last_login_or_api','last_agent_work']",
            ).unwrap();
            let profile = super::super::load("desk").unwrap();
            let reader = Reader::new("desk", &profile).unwrap();
            let day = today();
            let roster = Path::new("paid.csv");
            let input = "account,user_id,email,license,protected,assigned_on,suspended,seats_used,last_agent_work\n\
                example,42,lee@example.com,agent,false,2025-01-01,false,1,2025-02-01\n";
            fs::write(roster, input).unwrap();
            let answers = format!("2\npaid.csv\n{day}\n:deliver\n\n");
            let mut input_bytes = answers.as_bytes();
            let mut screen = Vec::new();
            let mut ui = Terminal {
                input: Some(&mut input_bytes),
                out: &mut screen,
                color: false,
            };
            reader.guided(&mut ui, Ok(None)).unwrap();
            reader
                .fetch_with(&mut ui, roster, day, CHECK, None, || {
                    panic!("offline check opened credentials")
                })
                .unwrap();
            let requests = Requests::default();
            let connect = || {
                let users = json!({"users":[{"id":42,"email":"lee@example.com","active":true,
                    "url":"https://example.zendesk.com/api/v2/users/42","role":"agent","suspended":false,
                    "last_login_at":format!("{day}T00:00:00Z"),"notes":"private"}]});
                Ok((
                    agent(
                        "example.zendesk.com",
                        "Bearer sample",
                        [response(200, users)],
                        &requests,
                    ),
                    zeroize::Zeroizing::new("sample".into()),
                ))
            };
            let error = reader
                .fetch_with(&mut ui, roster, day, INBOX, None, || {
                    fs::write(roster, input.replace(",42,", ",43,"))?;
                    connect()
                })
                .unwrap_err();
            assert!(error.to_string().contains("roster changed"));
            assert!(requests.lock().unwrap().is_empty());
            assert!(fs::read_dir("incoming").unwrap().next().is_none());
            fs::write(roster, input).unwrap();
            let prior = day.yesterday().unwrap();
            fs::write(
                format!("incoming/people-{prior}.csv"),
                input
                    .replace("last_agent_work\n", "last_agent_work,last_login_or_api\n")
                    .replace("2025-02-01\n", "2025-02-01,\n"),
            )
            .unwrap();
            let summary = Path::new("approved.json");
            let original = save_summary(summary);
            let checks = population(":counts", "approved.json\n");
            let error = reader
                .fetch_with(
                    &mut ui,
                    roster,
                    day,
                    Destination::Inbox(&checks),
                    None,
                    || {
                        fs::write(summary, format!("{original}\n"))?;
                        connect()
                    },
                )
                .unwrap_err();
            assert!(error.to_string().contains("portfolio summary changed"));
            assert!(requests.lock().unwrap().is_empty());
            fs::write(summary, original).unwrap();
            reader
                .fetch_with(
                    &mut ui,
                    roster,
                    day,
                    Destination::Inbox(&checks),
                    None,
                    connect,
                )
                .unwrap();
            let csv = fs::read_to_string(format!("incoming/people-{day}.csv")).unwrap();
            assert!(csv.ends_with(&format!(",zendesk,{day},{day}\n")) && !csv.contains("private"));
            let text = String::from_utf8(screen).unwrap();
            assert!(text.contains("send paid agent IDs to example.zendesk.com"));
            assert!(text.contains("Cancelled. No credential read or vendor contacted."));
            assert!(text.contains("GET requests: 1") && text.contains("1 audited"));
            assert!(!text.contains('@') && !text.contains("Your roster stays local"));
        });
    }

    #[test]
    fn google_licenses_only_delivers_complete_confirmed_edition_evidence() {
        reader_workspace("workspace-edition", || {
            use crate::apps::portfolio::Workspace;
            use crate::figma::mock::{Requests, agent, response};
            use serde_json::json;

            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let day = today();
            let settings = "version=1\napplication='google-workspace'\nworkspace='office'\n\
                account='C123'\ninbox='incoming'\n[policy]\nplan='business-standard'\n\
                signals=['last_login','last_active']\ncoverage_days=120\nlicenses.business-standard.inactive='review'";
            fs::write("seatwise.d/office.toml", settings).unwrap();
            let profile = super::super::load("office").unwrap();
            let reader = Reader::new("office", &profile).unwrap();
            let roster = Path::new("paid.csv");
            let path = Path::new("pages.json");
            let out = Path::new("result.csv");
            let file = format!("incoming/people-{day}.csv");
            let input = "account,user_id,email,license,protected,assigned_on,licenses_assigned,last_active\n\
                C123,42,lee@example.com,business-standard,false,2025-01-01,2,\n\
                C123,71,jo@example.com,business-standard,true,2025-01-01,2,\n";
            let pages = json!({"customer_id":"C123","as_of":day.to_string(),"pages":[{"items":[
                {"productId":"Google-Apps","skuId":"1010020028","userId":"jo@example.com"},
                {"productId":"Google-Apps","skuId":"1010020028","userId":"lee@example.com"}
            ]}]})
            .to_string();
            let reference = Some(Report::GoogleLicenses {
                path,
                period: 120,
                guided: false,
            });
            fs::write(roster, input).unwrap();
            fs::write(path, pages.replace("jo@", "other@")).unwrap();
            let mut screen = Vec::new();
            let mut ui = Terminal {
                input: None,
                out: &mut screen,
                color: false,
            };
            assert!(
                reader
                    .fetch_with(&mut ui, roster, day, INBOX, reference, || {
                        panic!("unmatched license opened credentials")
                    })
                    .is_err()
            );
            fs::write(path, &pages).unwrap();
            let answers = format!("8\npages.json\n120\npaid.csv\n{day}\n:deliver\n\n");
            let mut answers = answers.as_bytes();
            let mut terminal = Vec::new();
            reader
                .guided(
                    &mut Terminal {
                        input: Some(&mut answers),
                        out: &mut terminal,
                        color: false,
                    },
                    Ok(None),
                )
                .unwrap();
            let terminal = String::from_utf8(terminal).unwrap();
            assert!(
                terminal.contains("GET requests: 2")
                    && terminal.contains("each Directory ID to Google")
            );
            assert!(terminal.contains("Cancelled. No credential read or vendor contacted."));
            let requests = Requests::default();
            let user = |id, name| {
                json!({"id":id, "customerId":"C123","primaryEmail":format!("{name}@example.com"),
                "isAdmin":id=="71","isDelegatedAdmin":false,"archived":false,"suspended":false})
            };
            let connect = |status| {
                let replies = [
                    response(200, user("42", "lee")),
                    response(status, user("71", "jo")),
                ];
                Ok((
                    agent("admin.googleapis.com", "Bearer sample", replies, &requests),
                    zeroize::Zeroizing::new("sample".into()),
                ))
            };
            let error = reader
                .fetch_with(&mut ui, roster, day, INBOX, reference, || {
                    fs::write(path, format!("{pages}\n"))?;
                    connect(200)
                })
                .unwrap_err();
            assert!(error.to_string().contains("report changed"));
            assert!(requests.lock().unwrap().is_empty());
            fs::write(path, &pages).unwrap();
            for destination in [INBOX, Destination::Audit, Destination::File(out)] {
                let error = reader
                    .fetch_with(&mut ui, roster, day, destination, reference, || {
                        connect(429)
                    })
                    .unwrap_err();
                assert!(error.to_string().contains("rate limit"));
            }
            assert!(!out.exists() && fs::read_dir("incoming").unwrap().next().is_none());
            assert!(screen.is_empty());
            let second = settings
                .replace("office", "field")
                .replace("incoming", "other")
                .replace("business-standard", "enterprise-plus");
            fs::create_dir("other").unwrap();
            let mut ui = Terminal {
                input: None,
                out: &mut screen,
                color: false,
            };
            let drift = reader
                .fetch_with(&mut ui, roster, day, INBOX, None, || {
                    fs::write("seatwise.d/field.toml", &second)?;
                    let page = json!({"users":[user("42", "lee"), user("71", "jo")]});
                    Ok((
                        agent(
                            "admin.googleapis.com",
                            "Bearer sample",
                            [response(200, page)],
                            &requests,
                        ),
                        zeroize::Zeroizing::new("sample".into()),
                    ))
                })
                .unwrap_err();
            assert!(drift.to_string().contains("native format"), "{drift}");
            assert!(fs::read_dir("incoming").unwrap().next().is_none());
            let options = |operation: &str, output: &str| {
                let answers = format!("4\n{operation}\npaid.csv\n{day}\n{output}\n\n");
                let mut input = answers.as_bytes();
                let mut screen = Vec::new();
                super::super::guided_import(
                    &mut Terminal {
                        input: Some(&mut input),
                        out: &mut screen,
                        color: false,
                    },
                    "office".into(),
                )
                .unwrap();
                let screen = String::from_utf8(screen).unwrap();
                assert!(screen.contains("Only option 8") && screen.contains(":audit"));
                assert!(!screen.contains("Fetch from Google Workspace"));
                screen
            };
            for operation in ["2", "6\npages.json\n120"] {
                let screen = options(operation, ":deliver");
                assert!(screen.contains("isn't available") && !screen.contains(":deliver"));
            }
            assert!(options("8\npages.json\n120", "").contains(":deliver"));
            let blocked = reader
                .fetch_with(&mut ui, roster, day, INBOX, None, || {
                    panic!("login-only delivery opened credentials for a shared customer")
                })
                .unwrap_err();
            assert!(
                blocked
                    .to_string()
                    .contains("multiple editions require a google-workspace")
            );
            assert!(!Path::new(&file).exists());
            reader
                .fetch_with(&mut ui, roster, day, INBOX, reference, || connect(200))
                .unwrap();
            let csv = fs::read(&file).unwrap();
            let other = format!("other/people-{day}.csv");
            let field = format!(
                "account,user_id,email,license,protected,assigned_on,licenses_assigned,last_active,seatwise_app,seatwise_workspace,seatwise_as_of,seatwise_period,last_login\n\
                C123,99,pat@example.com,enterprise-plus,true,2025-01-01,1,,google-workspace,field,{day},120,\n"
            );
            let audit = |field: &str| {
                Workspace::from_files([
                    ("seatwise.d/office.toml", settings.as_bytes()),
                    ("seatwise.d/field.toml", second.as_bytes()),
                    (file.as_str(), csv.as_slice()),
                    (other.as_str(), field.as_bytes()),
                ])
                .unwrap()
                .audit(day)
            };
            let totals = audit(&field).unwrap().totals;
            assert_eq!(
                (totals.audited, totals.reviews, totals.keeps, totals.changes),
                (3, 1, 2, 0)
            );
            assert!(audit(&field.replace(",99,", ",42,")).is_err());
            assert!(audit(&field.replace("pat@", "LEE@")).is_err());
            fs::write(&other, field.replace("pat@", "LEE@")).unwrap();
            let screen = String::from_utf8(screen).unwrap();
            assert!(
                screen.contains("2 audited") && !screen.contains('@') && !screen.contains("C123")
            );

            fs::write(
                "seatwise.d/office.toml",
                settings.replace("inbox='incoming'\n", ""),
            )
            .unwrap();
            let first = super::super::load("office").unwrap();
            let screen = options("2", ":use");
            assert!(screen.contains("isn't available") && !screen.contains(":use"));
            assert!(options("8\npages.json\n120", "").contains(":use"));
            let preview = |name: &str| -> Result<String> {
                let answers = format!("{name}\n{day}\n\n");
                let mut input = answers.as_bytes();
                let mut output = Vec::new();
                super::super::wizard::copy_first_inventory(
                    &mut Terminal {
                        input: Some(&mut input),
                        out: &mut output,
                        color: false,
                    },
                    "office",
                    &first,
                )?;
                Ok(String::from_utf8(output)?)
            };
            let plain = input
                .replace("last_active\n", "last_active,last_login\n")
                .replace("2,\n", "2,,\n");
            fs::write("plain.csv", plain).unwrap();
            assert!(
                preview(&file)
                    .unwrap_err()
                    .to_string()
                    .contains("overlapping Workspace")
            );
            fs::write(&other, &field).unwrap();
            assert!(
                preview("plain.csv")
                    .unwrap_err()
                    .to_string()
                    .contains("require native Licensing")
            );
            assert!(
                preview(&file)
                    .unwrap()
                    .contains("Cancelled. No files or settings changed.")
            );
            let reader = Reader::new("office", &first).unwrap();
            let mut answers = &b"yes\n"[..];
            let mut ui = Terminal {
                input: Some(&mut answers),
                out: &mut Vec::new(),
                color: false,
            };
            let err = reader
                .fetch_with(
                    &mut ui,
                    roster,
                    day,
                    Destination::FirstInventory,
                    None,
                    || panic!("a login-only read cannot supply multiple Workspace editions"),
                )
                .unwrap_err();
            assert!(
                err.to_string()
                    .contains("multiple editions require a google-workspace")
            );
            reader
                .fetch_with(
                    &mut ui,
                    roster,
                    day,
                    Destination::FirstInventory,
                    reference,
                    || connect(200),
                )
                .unwrap();
            let saved = super::super::load("office").unwrap();
            assert_eq!(fs::read(saved.csv.unwrap()).unwrap(), csv);
        });
    }

    #[test]
    fn first_reader_inventory_requires_a_separate_save_and_rechecks_evidence_without_refetching() {
        reader_workspace("first-reader", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            let settings = Path::new("seatwise.d/dev.toml");
            let roster = Path::new("incoming/roster.csv");
            fs::write(settings, COPILOT).unwrap();
            fs::write(roster, ROSTER).unwrap();
            let profile = super::super::load("dev").unwrap();
            let day = today();
            let reader = Reader::new("dev", &profile).unwrap();
            let requests = crate::figma::mock::Requests::default();
            let csv = Path::new("seatwise.d").join(format!("inventory.dev.{day}.csv"));
            let fetch = |answers: &str| -> Result<()> {
                let mut input = answers.as_bytes();
                reader.fetch_with(
                    &mut Terminal {
                        input: Some(&mut input),
                        out: &mut Vec::new(),
                        color: false,
                    },
                    roster,
                    day,
                    Destination::FirstInventory,
                    None,
                    || copilot_read(day, &requests),
                )
            };
            fetch("\n").unwrap();
            assert!(!csv.exists());
            assert_eq!(fs::read_to_string(settings).unwrap(), COPILOT);
            fs::write(&csv, "existing").unwrap();
            assert!(fetch("y\n").is_err());
            assert_eq!(fs::read_to_string(&csv).unwrap(), "existing");
            fs::remove_file(&csv).unwrap();
            let stage = settings.with_extension("toml.tmp");
            fs::write(&stage, "busy").unwrap();
            assert!(fetch("y\n").is_err());
            assert!(!csv.exists());
            assert_eq!(fs::read_to_string(settings).unwrap(), COPILOT);
            fs::remove_file(stage).unwrap();
            fetch("yes\n").unwrap();
            assert_eq!(requests.lock().unwrap().len(), 3);
            assert_eq!(super::super::load("dev").unwrap().csv.as_ref(), Some(&csv));
            assert!(
                fs::read_to_string(csv)
                    .unwrap()
                    .contains("last_copilot_activity")
            );
        });
    }

    #[test]
    fn guarded_reader_delivery_checks_before_credentials_and_rechecks_after_collection() {
        reader_workspace("guarded-reader", || {
            use super::super::load;
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write(
                "seatwise.d/dev.toml",
                format!("inbox='incoming'\n{COPILOT}"),
            )
            .unwrap();
            let day = today();
            let prior = day.yesterday().unwrap();
            fs::write(format!("incoming/people-{prior}.csv"),
                "account,user_id,email,license,protected,assigned_on,last_active,last_copilot_activity\n\
                 sample-org,42,kit@example.com,copilot,false,2025-01-01,2025-01-02,\n").unwrap();
            let roster = Path::new("roster.csv");
            fs::write(roster, ROSTER).unwrap();
            let profile = load("dev").unwrap();
            let reader = Reader::new("dev", &profile).unwrap();
            let path = Path::new("approved.json");
            let mut screen = Vec::new();
            let mut ui = Terminal {
                input: None,
                out: &mut screen,
                color: false,
            };
            let original = save_summary(path);

            let answers = format!("2\nroster.csv\n{day}\n:both\napproved.json\nbad\n:show\n");
            let mut input = answers.as_bytes();
            let mut output = Vec::new();
            reader
                .guided(
                    &mut Terminal {
                        input: Some(&mut input),
                        out: &mut output,
                        color: false,
                    },
                    Ok(None),
                )
                .unwrap();
            let output = String::from_utf8(output).unwrap();
            assert!(output.contains("No credential read") && output.contains("counts match"));
            assert!(
                !output.contains("and deliver to the saved inbox now?") && !output.contains('@')
            );
            let pin = output
                .split_once("Roster pin: ")
                .unwrap()
                .1
                .lines()
                .next()
                .unwrap();
            let checks = population(":both", &format!("approved.json\n{pin}\n"));
            let blocked = || {
                reader
                    .fetch_with(
                        &mut Terminal {
                            input: None,
                            out: &mut Vec::new(),
                            color: false,
                        },
                        roster,
                        day,
                        Destination::Inbox(&checks),
                        None,
                        || panic!("unreviewed roster or reference opened credentials"),
                    )
                    .unwrap_err()
                    .to_string()
            };
            fs::write(
                roster,
                format!("{ROSTER}sample-org,43,lee@example.com,copilot,true,2025-01-01,\n"),
            )
            .unwrap();
            assert!(blocked().contains("inventory counts changed"));
            fs::write(roster, ROSTER.replace(",42,", ",43,")).unwrap();
            assert!(blocked().contains("roster pin mismatch"));
            let settings = "seatwise.d/dev.toml";
            let initial = fs::read_to_string(settings).unwrap();
            fs::write(
                settings,
                format!("scheduled_roster_sha256='{pin}'\n{initial}"),
            )
            .unwrap();
            let pinned = load("dev").unwrap();
            let guarded = Reader::new("dev", &pinned).unwrap();
            for destination in [
                Destination::Inbox(&Population::NONE),
                Destination::Check(&Population::NONE),
            ] {
                let err = guarded
                    .fetch_with(&mut ui, roster, day, destination, None, || {
                        panic!("saved roster mismatch must stop before reading credentials")
                    })
                    .unwrap_err();
                assert!(err.to_string().contains("saved roster pin mismatch"));
            }
            assert_eq!(fs::read_dir("incoming").unwrap().count(), 1);
            fs::write(settings, initial).unwrap();
            fs::write(roster, ROSTER).unwrap();
            fs::write(path, "{}").unwrap();
            assert!(!blocked().contains(pin));
            fs::write(path, &original).unwrap();
            let requests = crate::figma::mock::Requests::default();
            let drift = reader
                .fetch_with(
                    &mut ui,
                    roster,
                    day,
                    Destination::Inbox(&checks),
                    None,
                    || {
                        fs::write(path, format!("{original}\n"))?;
                        copilot_read(day, &requests)
                    },
                )
                .unwrap_err();
            assert!(drift.to_string().contains("portfolio summary changed"));
            assert!(!requests.lock().unwrap().is_empty());
            assert_eq!(fs::read_dir("incoming").unwrap().count(), 1);
            fs::write(path, original).unwrap();
            reader
                .fetch_with(
                    &mut ui,
                    roster,
                    day,
                    Destination::Inbox(&checks),
                    None,
                    || copilot_read(day, &requests),
                )
                .unwrap();
            let saved = fs::read_to_string(format!("incoming/people-{day}.csv")).unwrap();
            assert!(saved.ends_with(&format!("github-copilot,{day},{day}\n")));
            assert!(!String::from_utf8(screen).unwrap().contains(pin));
        });
    }

    #[test]
    fn reader_outputs_recheck_inputs() {
        reader_workspace("delivery", check_reader_outputs);
    }

    fn check_reader_outputs() {
        fs::create_dir("seatwise.d").unwrap();
        fs::create_dir("incoming").unwrap();
        let day = today();
        let file = format!("incoming/people-{day}.csv");
        let path = Path::new("seatwise.d/dev.toml");
        let settings = format!("inbox='incoming'\n{COPILOT}");
        fs::write(path, &settings).unwrap();
        let roster = Path::new("roster.csv");
        fs::write(roster, ROSTER).unwrap();
        let profile = super::super::load("dev").unwrap();
        let reader = Reader::new("dev", &profile).unwrap();
        let requests = crate::figma::mock::Requests::default();
        let mut output = Vec::new();
        let mut ui = Terminal {
            input: None,
            out: &mut output,
            color: false,
        };
        fs::write(roster, ROSTER.replace(",42,", ",43,")).unwrap();
        let err = reader
            .fetch_with(&mut ui, roster, day, INBOX, None, || {
                copilot_read(day, &requests)
            })
            .unwrap_err();
        assert!(
            err.to_string().contains("assignments do not match"),
            "{err}"
        );
        fs::write(roster, ROSTER).unwrap();
        let blocked = reader
            .fetch_with(
                &mut ui,
                roster,
                day,
                Destination::File(Path::new(&file)),
                None,
                || panic!("reserved delivery path opened credentials"),
            )
            .unwrap_err();
        assert!(blocked.to_string().contains("reserved for inbox delivery"));
        let future = format!("other/people-{day}.csv");
        fs::create_dir("other").unwrap();
        let peer = "seatwise.d/peer.toml";
        let drift = reader
            .fetch_with(&mut ui, roster, day, Destination::File(Path::new(&future)), None, || {
                fs::write(peer, "version=1\napplication='custom'\nworkspace='peer'\ninbox='other'\n[policy]")?;
                copilot_read(day, &requests)
            })
            .unwrap_err();
        assert!(drift.to_string().contains("reserved for inbox delivery"));
        assert!(!Path::new(&future).exists());
        fs::remove_file(peer).unwrap();
        let out = Path::new("enriched.csv");
        let err = reader
            .fetch_with(&mut ui, roster, day, INBOX, None, || {
                fs::File::create(roster)?.set_len(64 * 1024 * 1024 + 1)?;
                copilot_read(day, &requests)
            })
            .unwrap_err();
        assert!(err.to_string().contains("64 MiB"), "{err}");
        assert!(fs::read_dir("incoming").unwrap().next().is_none());
        fs::write(roster, ROSTER).unwrap();
        for (source, changed, reason) in [
            (
                path,
                settings.replace("days=60", "days=30"),
                "profile changed",
            ),
            (roster, ROSTER.replace("false", "true"), "roster changed"),
        ] {
            let original = fs::read(source).unwrap();
            for destination in [Destination::Audit, Destination::File(out), INBOX] {
                let err = reader
                    .fetch_with(&mut ui, roster, day, destination, None, || {
                        fs::write(source, &changed)?;
                        copilot_read(day, &requests)
                    })
                    .unwrap_err();
                assert!(err.to_string().contains(reason), "{err}");
                assert!(!out.exists() && fs::read_dir("incoming").unwrap().next().is_none());
                fs::write(source, &original).unwrap();
            }
        }
        assert!(!String::from_utf8_lossy(&output).contains("assignments:"));
        let mut terminal_input = std::io::empty();
        let mut ui = Terminal {
            input: Some(&mut terminal_input),
            out: &mut output,
            color: false,
        };
        for destination in [Destination::Audit, Destination::File(out)] {
            reader
                .fetch_with(&mut ui, roster, day, destination, None, || {
                    copilot_read(day, &requests)
                })
                .unwrap();
        }
        let other = Path::new("seatwise.d/other.toml");
        let err = reader
            .fetch_with(&mut ui, roster, day, INBOX, None, || {
                fs::write(
                    other,
                    settings.replace("workspace='dev'", "workspace='other'"),
                )?;
                copilot_read(day, &requests)
            })
            .unwrap_err();
        assert!(err.to_string().contains("separate inbox"), "{err}");
        fs::remove_file(other).unwrap();
        assert!(fs::read_dir("incoming").unwrap().next().is_none());
        let err = reader
            .fetch_with(&mut ui, roster, day, INBOX, None, || {
                fs::write(&file, "another delivery")?;
                copilot_read(day, &requests)
            })
            .unwrap_err();
        assert!(err.to_string().contains("same day"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "another delivery");
        fs::remove_file(&file).unwrap();
        reader
            .fetch_with(&mut ui, roster, day, INBOX, None, || {
                copilot_read(day, &requests)
            })
            .unwrap();
        let saved = fs::read(&file).unwrap();
        assert_eq!(fs::read(out).unwrap(), saved);
        assert_eq!(profile.check_import(&saved, day).unwrap(), 1);
        assert!(String::from_utf8_lossy(&saved).contains(&format!("github-copilot,{day},{day}")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&file).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        use super::super::portfolio::{ScheduleFiles, check_all};
        let schedule = ScheduleFiles {
            expected_date: Some(day),
            ..ScheduleFiles::default()
        };
        assert_eq!(
            check_all(&mut ui, false, schedule, None).unwrap(),
            std::process::ExitCode::SUCCESS
        );
        let err = reader
            .fetch_with(&mut ui, roster, day, INBOX, None, || {
                panic!("duplicate delivery opened credentials")
            })
            .unwrap_err();
        assert!(err.to_string().contains("same day"));
        assert_eq!(fs::read(file).unwrap(), saved);
        assert_eq!(fs::read_to_string(roster).unwrap(), ROSTER);
        assert_eq!(fs::read_dir("incoming").unwrap().count(), 1);
        let text = String::from_utf8(output).unwrap();
        assert!(
            text.contains("assignments: 1 | proposals: 0 | reviews: 0 | keeps: 1"),
            "{text}"
        );
        assert!(text.contains("No file written.") && !text.contains("Show individual"));
        assert!(!text.contains("2025-01-02"));
        assert!(text.contains("1 audited") && !text.contains('@') && !text.contains("sample-org"));
    }
}
