use std::fs;
use std::io::Write;
use std::path::Path;

use jiff::civil::Date;

use super::{
    Policy, Profile, Result, Terminal, check_collection_profile, parse_date, portfolio::delivery,
    write_private_file,
};
use crate::apps::usage::Adapter;
use crate::apps::{EvidenceDate, SourceKind};
use crate::cli::credential::Credential;
use crate::people::today;

pub(super) enum Destination<'a> {
    Check,
    Audit,
    Inbox,
    File(&'a Path),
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
        destination: Destination<'_>,
    ) -> Result<()> {
        self.fetch_with(ui, roster, as_of, destination, || {
            Ok((crate::http::agent(), self.credential.read()?))
        })
    }

    fn fetch_with(
        &self,
        ui: &mut Terminal<'_>,
        roster: &Path,
        as_of: Date,
        destination: Destination<'_>,
        connect: impl FnOnce() -> Result<(ureq::Agent, zeroize::Zeroizing<String>)>,
    ) -> Result<()> {
        let adapter = self.adapter()?;
        check_date(&adapter, as_of)?;
        let inbox = match destination {
            Destination::Inbox => {
                let (current, inbox) = delivery::destination(self.key, as_of, &[roster])?;
                check_collection_profile(Some(self.profile), &current)?;
                Some(inbox)
            }
            Destination::File(out) => {
                if !out.extension().is_some_and(|s| s == "csv") || out.try_exists()? {
                    return Err("use a new .csv output path".into());
                }
                None
            }
            Destination::Check | Destination::Audit => None,
        };
        let read_roster = || fs::read(roster).map_err(|_| "cannot read the trusted roster");
        let input = read_roster()?;
        let prepared = adapter.prepare(&self.profile.workspace, self.policy, &input, as_of)?;
        prepared.require_columns(self.profile.ownership_columns())?;
        if let Some(days) = adapter.event_period() {
            super::warn_event_limit(ui, days, self.policy.window_for(adapter.signal()))?;
        }
        if matches!(destination, Destination::Check) {
            writeln!(
                ui.out,
                "{} assignments checked locally. Missing or invalid independent activity on {}.\nNo credential read or vendor contacted. Permissions and roster completeness not verified.",
                prepared.assignments(),
                prepared.missing_activity
            )?;
            return Ok(());
        }
        let csv = {
            let (agent, token) = connect()?;
            prepared.enrich(&agent, &token)?
        };
        // A paginated read can outlive the original profile, roster or UTC day.
        let recheck = |current: &Profile| -> Result<()> {
            check_collection_profile(Some(self.profile), current)?;
            if read_roster()? != input {
                return Err("roster changed during fetch; review the source again".into());
            }
            check_date(&adapter, as_of)
        };
        if let Some(expected) = inbox {
            let message = delivery::publish(self.key, as_of, &[roster], |current, inbox| {
                if expected != inbox {
                    return Err("inbox changed during fetch; review the source again".into());
                }
                recheck(current)?;
                Ok(csv)
            })?;
            writeln!(ui.out, "{message}")?;
            return Ok(());
        }
        recheck(&super::load(self.key).map_err(|_| "cannot recheck profile after fetch")?)?;
        let Destination::File(out) = destination else {
            let message = super::audit_joined(ui, self.profile, &csv, as_of)?;
            writeln!(ui.out, "{message}")?;
            return Ok(());
        };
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
                    return self.fetch(ui, Path::new(&roster), as_of, Destination::Check);
                }
                check_date(&adapter, as_of)?;
                let out = ui.prompt(if self.profile.inbox.is_some() {
                    "New private CSV path, :audit for totals only or :deliver to the saved inbox (Enter to cancel):"
                } else {
                    "New private CSV path or :audit for totals without saving (Enter to cancel):"
                })?;
                let destination = match out.as_str() {
                    "" => return Ok(()),
                    ":audit" => Destination::Audit,
                    ":deliver" => {
                        if self.profile.inbox.is_none() {
                            return Err("configure a dedicated inbox first".into());
                        }
                        writeln!(
                            ui.out,
                            "This will publish the complete private inventory to the saved inbox for scheduled audits."
                        )?;
                        Destination::Inbox
                    }
                    path => Destination::File(Path::new(path)),
                };
                writeln!(
                    ui.out,
                    "This reads the saved OS credential and may retrieve activity for the whole account. Your roster stays local. No licenses change."
                )?;
                let action = if matches!(destination, Destination::Inbox) {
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
                self.fetch(ui, Path::new(&roster), as_of, destination)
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
                    "version=1\napplication='slack'\nworkspace='west'\naccount='T1'\ninbox='incoming'\n\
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
        let cancelled = guided("pro", &format!("2\nabsent.csv\n{}\n:audit\n\n", today()));
        assert!(cancelled.contains("Fetch from Slack for account T1 now? [y/N]"));
        assert!(cancelled.contains("Cancelled. No credential read or vendor contacted."));
        let cancelled = guided("pro", &format!("2\nabsent.csv\n{}\n:deliver\n\n", today()));
        assert!(cancelled.contains("and deliver to the saved inbox now? [y/N]"));
        assert!(cancelled.contains("Cancelled. No credential read or vendor contacted."));
    }

    const COPILOT: &str = "version=1\napplication='github-copilot'\nworkspace='dev'\naccount='sample-org'\n\
         [policy]\nplan='business'\ndays=60\ncoverage_days=90\n\
         signals=['last_copilot_activity','last_active']\nlicenses.copilot.inactive='remove_addon'";
    const ROSTER: &str = "account,user_id,email,license,protected,assigned_on,last_active\n\
                          sample-org,42,kit@example.com,copilot,false,2025-01-01,2025-01-02\n";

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
        fs::write(&roster, ROSTER.replace("sample-org", "other-org")).unwrap();
        let err = reader
            .fetch_with(&mut ui, &roster, day, Destination::Audit, || {
                panic!("invalid roster opened credentials")
            })
            .unwrap_err();
        assert!(err.to_string().contains("account does not match"));
        fs::write(&roster, ROSTER).unwrap();
        reader
            .fetch_with(&mut ui, &roster, day, Destination::Check, || {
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

    #[test]
    fn reader_outputs_recheck_inputs() {
        // Run the real workspace loader without changing the other tests' working directory.
        const CHILD: &str = "SEATWISE_TEST_READER_DELIVERY";
        if std::env::var_os(CHILD).is_none() {
            let dir =
                std::env::temp_dir().join(format!("seatwise-delivery-{}", std::process::id()));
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
            return;
        }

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
            .fetch_with(&mut ui, roster, day, Destination::Inbox, || {
                copilot_read(day, &requests)
            })
            .unwrap_err();
        assert!(
            err.to_string().contains("assignments do not match"),
            "{err}"
        );
        fs::write(roster, ROSTER).unwrap();
        let out = Path::new("enriched.csv");
        for (source, changed, reason) in [
            (
                path,
                settings.replace("days=60", "days=30"),
                "profile changed",
            ),
            (roster, ROSTER.replace("false", "true"), "roster changed"),
        ] {
            let original = fs::read(source).unwrap();
            for destination in [
                Destination::Audit,
                Destination::File(out),
                Destination::Inbox,
            ] {
                let err = reader
                    .fetch_with(&mut ui, roster, day, destination, || {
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
                .fetch_with(&mut ui, roster, day, destination, || {
                    copilot_read(day, &requests)
                })
                .unwrap();
        }
        let other = Path::new("seatwise.d/other.toml");
        let err = reader
            .fetch_with(&mut ui, roster, day, Destination::Inbox, || {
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
            .fetch_with(&mut ui, roster, day, Destination::Inbox, || {
                fs::write(&file, "another delivery")?;
                copilot_read(day, &requests)
            })
            .unwrap_err();
        assert!(err.to_string().contains("same day"));
        assert_eq!(fs::read_to_string(&file).unwrap(), "another delivery");
        fs::remove_file(&file).unwrap();
        reader
            .fetch_with(&mut ui, roster, day, Destination::Inbox, || {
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
            check_all(&mut ui, false, schedule).unwrap(),
            std::process::ExitCode::SUCCESS
        );
        let err = reader
            .fetch_with(&mut ui, roster, day, Destination::Inbox, || {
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
