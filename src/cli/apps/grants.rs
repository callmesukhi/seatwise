//! Compare the selected directory evidence with the other local grant sources,
//! without opening their inventories, impact checks or credentials.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use super::{
    FlatSource, Profile, ROOT, Result, Terminal, directory_reader, discovery::eligible_profile,
    handoff, parse_date, path, profile_keys,
};
use crate::apps::collector::Scope;
use crate::apps::evidence::Owner;
use crate::apps::grants::{
    Authorities, DirectComparison, DirectoryCheck, DirectoryFile, EntraGroupComparison, EntraRoles,
    ExportSummary, GrantRecord, Grants, GroupComparison, OktaGroupComparison, OktaUsers, Ownership,
    OwnershipRecords, ProviderHistory, ProviderOutcomes, ProviderReference, Source,
    read_grant_file, schema,
};
use crate::apps::portfolio::{ScheduleChecks, document::ReviewId};

pub(super) fn inputs(profile: &Profile) -> serde_json::Value {
    let files: Vec<_> = profile
        .grant_inputs()
        .iter()
        .map(|input| input.key)
        .collect();
    json!({"format":schema::FORMAT, "files":files})
}

pub(super) fn formats(ui: &mut Terminal<'_>, json: bool) -> Result<()> {
    if json {
        let routes: BTreeMap<_, _> = schema::DIRECTORY_OWNERS
            .iter()
            .copied()
            .chain([Owner::Direct, Owner::DirectScim, Owner::Middleware])
            .map(|owner| (owner, schema::flat_routes(owner)))
            .collect();
        let report = json!({
            "kind":"assignment_inputs", "version":1, "format":schema::FORMAT,
            "files":schema::FILES, "directory_owners":schema::DIRECTORY_OWNERS,
            "directory_kinds":schema::DIRECTORY_KINDS,
            "flat_routes":routes, "indirect":schema::INDIRECT,
        });
        writeln!(ui.out, "{report}")?;
        return Ok(());
    }
    writeln!(
        ui.out,
        "{} | Offline assignment evidence, not vendor exports or approvals.",
        schema::FORMAT
    )?;
    for file in schema::FILES {
        writeln!(ui.out, "  {}: {}", file.key, file.columns.join(","))?;
    }
    writeln!(
        ui.out,
        "Use bound-flat with --bound-grants for application account and user ID checks, or flat for email matching.\nPair assignments with memberships. Add group-links for nested groups.\nCombine formats only for separate authorities on the same UTC date.\nKeep all application dependencies. Access checks require independent evidence.\nFor verification, collect observations from the application after manual work.\nExample: seatwise app grant-formats --template bound-flat --out grants.csv\nCheck completed assignments without a roster: seatwise app check-grants --help"
    )?;
    Ok(())
}

pub(super) fn template(ui: &mut Terminal<'_>, key: &str, out: &Path) -> Result<()> {
    let input = schema::FILES
        .iter()
        .find(|f| f.key == key)
        .ok_or("unknown assignment file; see `seatwise app grant-formats`")?;
    super::write_csv_header(out, "assignment evidence", input.columns.iter().copied())?;
    writeln!(
        ui.out,
        "Blank {key} header saved. Fill from independent evidence."
    )?;
    Ok(())
}

pub(super) fn guided(ui: &mut Terminal<'_>) -> Result<()> {
    formats(ui, false)?;
    let key = ui.prompt(
        "Grant CSVs: :check one, :compare same day, :history across days.\nEntra/Okta JSON: :provider same day, :drift across days.\nEnter a choice or a blank template key (Enter to cancel):",
    )?;
    if matches!(key.as_str(), ":provider" | ":drift") {
        return CompareProvider::guided(ui, key == ":drift");
    }
    if matches!(key.as_str(), ":check" | ":compare" | ":history") {
        return guided_preflight(ui, &key);
    }
    if !key.is_empty() {
        let out = ui.prompt("New private .csv path (Enter to cancel):")?;
        if !out.is_empty() {
            template(ui, &key, Path::new(&out))?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub struct CompareProvider {
    /// Reference UTC date. Applies to both reports unless --candidate-as-of is set.
    #[arg(long, value_parser = parse_date)]
    as_of: Date,
    /// Diagnose changes on a strictly later UTC date, not same-snapshot agreement.
    #[arg(long, value_parser = parse_date, value_name = "YYYY-MM-DD")]
    candidate_as_of: Option<Date>,
    /// Independently reviewed TOML role or tier map.
    #[arg(long)]
    map: PathBuf,
    /// Trusted lowercase SHA-256 of the reviewed map.
    #[arg(long)]
    map_sha256: String,
    /// Complete reference JSON: entra_app_roles, entra_groups, okta_app_users or okta_groups.
    #[arg(long)]
    reference: PathBuf,
    /// Trusted lowercase SHA-256 of the original reference.
    #[arg(long)]
    reference_sha256: String,
    /// Separate JSON export in the same format under the same map.
    #[arg(long)]
    candidate: PathBuf,
    /// Print only aggregate results, without identifiers or paths.
    #[arg(long)]
    json: bool,
}

impl CompareProvider {
    fn guided(ui: &mut Terminal<'_>, later: bool) -> Result<()> {
        ui.step("Compare complete Entra or Okta reports offline. Use independently retained digests. Enter cancels.")?;
        let day = ui.prompt(if later {
            "Reference UTC date (YYYY-MM-DD):"
        } else {
            "Shared UTC snapshot date (YYYY-MM-DD):"
        })?;
        if day.is_empty() {
            return Ok(());
        }
        let candidate_as_of = if later {
            let candidate = ui.prompt("Later candidate UTC date (YYYY-MM-DD):")?;
            if candidate.is_empty() {
                return Ok(());
            }
            Some(parse_date(&candidate)?)
        } else {
            None
        };
        let Some([map, map_sha256, reference, reference_sha256, candidate]) =
            super::handoff::prompt_artifacts(
                ui,
                [
                    "Reviewed provider map TOML:",
                    "Trusted map SHA-256:",
                    "Original provider report JSON:",
                    "Trusted reference SHA-256:",
                    "Candidate report JSON:",
                ],
            )?
        else {
            return Ok(());
        };
        let _ = Self {
            as_of: parse_date(&day)?,
            candidate_as_of,
            map: map.into(),
            map_sha256,
            reference: reference.into(),
            reference_sha256,
            candidate: candidate.into(),
            json: false,
        }
        .run(ui)?;
        Ok(())
    }

    pub(super) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        use crate::cli::managed::read_artifact;
        let today = crate::people::today();
        if self.as_of > today || self.candidate_as_of.is_some_and(|day| day > today) {
            return Err("use a non-future export date".into());
        }
        if self.reference.canonicalize()? == self.candidate.canonicalize()? {
            return Err("provide separate reference and candidate paths".into());
        }
        let reference = ProviderReference {
            map: &read_artifact(&self.map, "provider map", 1)?,
            map_sha256: &self.map_sha256,
            reference: &read_artifact(&self.reference, "reference provider report", 16)?,
            reference_sha256: &self.reference_sha256,
        };
        let candidate = read_artifact(&self.candidate, "candidate provider report", 16)?;
        let passed = if let Some(day) = self.candidate_as_of {
            let history = reference.compare_later(self.as_of, day, &candidate)?;
            let unchanged = history.counts.reconciled();
            if self.json {
                let report = json!({
                    "kind":"provider_report_history", "version":1,
                    "reference_as_of":self.as_of.to_string(), "candidate_as_of":day.to_string(),
                    "unchanged":unchanged, "counts":history.counts, "changes":history.changes,
                });
                writeln!(ui.out, "{report}")?;
            } else {
                writeln!(ui.out, "Provider assignments: {} to {day} UTC", self.as_of)?;
                display_history(ui, &history)?;
            }
            unchanged
        } else {
            let counts = reference.compare(self.as_of, &candidate)?;
            let passed = counts.reconciled();
            if self.json {
                let report = json!({
                    "kind":"provider_report_comparison", "version":1,
                    "reconciled":passed, "counts":counts,
                });
                writeln!(ui.out, "{report}")?;
            } else {
                display_provider(ui, "comparison", &counts)?;
                if !passed {
                    writeln!(
                        ui.out,
                        "Reports differ. Investigate before using the candidate."
                    )?;
                }
                writeln!(
                    ui.out,
                    "Reports only. Check the roster and directory CSVs separately with `seatwise app ownership PROFILE`."
                )?;
            }
            passed
        };
        Ok(if passed {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        })
    }
}

fn display_history(ui: &mut Terminal<'_>, history: &ProviderHistory) -> Result<()> {
    display_provider(ui, "history", &history.counts)?;
    let changes = &history.changes;
    if history.counts.differs > 0 || history.counts.changed_groups > 0 {
        writeln!(ui.out, "Changed fields (counts may overlap):")?;
        for (label, count) in [
            ("User tiers", changes.user_tiers),
            (
                "Direct Entra assignment IDs",
                changes.entra_direct_assignments,
            ),
            ("Group memberships", changes.memberships),
            ("Okta account links", changes.okta_links),
            ("Okta app-user statuses", changes.okta_statuses),
            ("Group tiers", changes.group_tiers),
            (
                "Entra group assignment IDs",
                changes.entra_group_assignments,
            ),
            ("Okta group priorities", changes.okta_priorities),
        ] {
            if count > 0 {
                writeln!(ui.out, "  {label}: {count}")?;
            }
        }
    }
    writeln!(
        ui.out,
        "Reports only. Check rosters and grants separately before replacing an ownership pin."
    )?;
    Ok(())
}

pub(super) fn display_provider(
    ui: &mut Terminal<'_>,
    stage: &str,
    c: &ProviderOutcomes,
) -> Result<()> {
    writeln!(
        ui.out,
        "Provider {stage}: {} matched | {} differ | {} missing | {} unexpected | groups: {} changed, {} missing, {} unexpected",
        c.matched,
        c.differs,
        c.missing,
        c.unexpected,
        c.changed_groups,
        c.missing_groups,
        c.unexpected_groups
    )?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
pub(super) struct GrantFiles {
    /// Complete flat grant CSV. With --assignments, include only separate authorities.
    #[arg(long)]
    grants: Option<PathBuf>,
    /// Flat grants with application account and user_id bindings, instead of --grants.
    #[arg(long, requires = "account", conflicts_with = "grants")]
    bound_grants: Option<PathBuf>,
    /// Complete directory grant-to-application mappings, paired with --memberships.
    #[arg(long, requires = "memberships")]
    assignments: Option<PathBuf>,
    /// Complete effective directory memberships, paired with --assignments.
    #[arg(long, requires = "assignments")]
    memberships: Option<PathBuf>,
    /// Direct child-to-parent group links for the same directory exports.
    #[arg(long, requires_all = ["assignments", "memberships"])]
    group_links: Option<PathBuf>,
}

impl GrantFiles {
    pub(super) fn source(&self) -> Result<Option<Source>> {
        let flat = match (&self.grants, &self.bound_grants) {
            (None, None) => None,
            (Some(path), None) => Some(FlatSource::Legacy(path.clone())),
            (None, Some(bound)) => Some(FlatSource::Bound {
                bound: bound.clone(),
            }),
            _ => return Err("choose either --grants or --bound-grants".into()),
        };
        Ok(match (&self.assignments, &self.memberships) {
            (Some(assignments), Some(memberships)) => Some(Source::Directory {
                assignments: assignments.clone(),
                memberships: memberships.clone(),
                group_links: self.group_links.clone(),
                flat,
            }),
            (None, None) if self.group_links.is_none() => flat.map(Source::Flat),
            _ => {
                return Err(
                    "supply --assignments and --memberships together for directory exports".into(),
                );
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, clap::Args)]
#[command(group(clap::ArgGroup::new("exports").required(true).multiple(true).args(["grants", "bound_grants", "assignments"])))]
pub struct Preflight {
    /// Mapped application catalog key, including custom.
    application: String,
    /// Subscription workspace key, not a profile path.
    #[arg(long)]
    workspace: String,
    /// Independent application account ID for --bound-grants only.
    #[arg(long, requires = "bound_grants", conflicts_with = "grants")]
    account: Option<String>,
    /// UTC date for the candidate and, unless comparing across days, the reference.
    #[arg(long, value_parser = parse_date)]
    as_of: Date,
    /// Independent number of distinct email and license pairs for this subscription.
    #[arg(long)]
    expect_count: usize,
    #[command(flatten)]
    files: GrantFiles,
    /// Compare with a separate trusted CSV or, for --assignments, a folder of layout-key.csv files.
    #[arg(long, value_name = "PATH")]
    reference: Option<PathBuf>,
    /// Compare across days using this earlier UTC date for the trusted reference.
    #[arg(long, value_parser = parse_date, requires_all = ["reference", "reference_count"])]
    reference_as_of: Option<Date>,
    /// Independent assignment count on the earlier day, even if unchanged.
    #[arg(long, requires = "reference_as_of")]
    reference_count: Option<usize>,
    /// Print aggregate counts without identities, paths or subscription names.
    #[arg(long)]
    json: bool,
}

struct GrantReference {
    path: PathBuf,
    earlier: Option<(Date, usize)>,
}

impl Preflight {
    pub(super) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        let scope = Scope {
            application: &self.application,
            workspace: &self.workspace,
            account: self.account.as_deref(),
        };
        preflight(
            ui,
            scope,
            self.as_of,
            self.expect_count,
            self.files
                .source()?
                .ok_or("supply a complete assignment export")?,
            self.reference.as_ref().map(|path| GrantReference {
                path: path.clone(),
                earlier: self.reference_as_of.zip(self.reference_count),
            }),
            self.json,
        )
    }
}

fn guided_preflight(ui: &mut Terminal<'_>, mode: &str) -> Result<()> {
    ui.step("Check complete exports without a profile or roster. Enter cancels required fields.")?;
    if mode == ":history" {
        writeln!(
            ui.out,
            "Start with the later export. Use the same layouts and independent counts for both days."
        )?;
    } else if mode == ":compare" {
        writeln!(
            ui.out,
            "Start with the candidate. Use the same snapshot and layout for the trusted reference."
        )?;
    }
    let Some([application, workspace, date, count, path]) = super::handoff::prompt_artifacts(
        ui,
        [
            "Mapped application key:",
            "Subscription workspace key:",
            "UTC export date (YYYY-MM-DD):",
            "Independent count of email and license pairs in this subscription:",
            "Complete flat grants or directory assignments CSV:",
        ],
    )?
    else {
        return Ok(());
    };
    let source = super::wizard::grant_source(ui, path, Owner::Hybrid, true)?;
    let account = if source.bound() {
        let value = ui.prompt("Independent application account ID (Enter to cancel):")?;
        if value.is_empty() {
            return Ok(());
        }
        Some(value)
    } else {
        None
    };
    let scope = Scope {
        application: &application,
        workspace: &workspace,
        account: account.as_deref(),
    };
    let reference = if mode != ":check" {
        let earlier = if mode == ":history" {
            let Some([date, count]) = super::handoff::prompt_artifacts(
                ui,
                [
                    "Earlier reference UTC date (YYYY-MM-DD):",
                    "Independent assignment count on that earlier day:",
                ],
            )?
            else {
                return Ok(());
            };
            Some((
                parse_date(&date)?,
                count
                    .parse()
                    .map_err(|_| "enter a whole assignment count")?,
            ))
        } else {
            None
        };
        let prompt = match &source {
            Source::Flat(_) => "Separate trusted reference CSV:",
            Source::Directory { .. } => {
                let names = source
                    .inputs()
                    .iter()
                    .map(|(input, _)| format!("{}.csv", input.key))
                    .collect::<Vec<_>>();
                writeln!(ui.out, "Include only: {}", names.join(", "))?;
                "Separate trusted reference folder:"
            }
        };
        let path = ui.prompt(prompt)?;
        if path.is_empty() {
            return Ok(());
        }
        Some(GrantReference {
            path: path.into(),
            earlier,
        })
    } else {
        None
    };
    let _ = preflight(
        ui,
        scope,
        parse_date(&date)?,
        count
            .parse()
            .map_err(|_| "enter a whole assignment count")?,
        source,
        reference,
        false,
    )?;
    Ok(())
}

fn read_reference(path: &Path, source: &Source, scope: Scope<'_>, day: Date) -> Result<Grants> {
    let reference = path.canonicalize()?;
    let mut layouts = Vec::new();
    for (input, candidate) in source.inputs() {
        let file = candidate.canonicalize()?;
        if file == reference || file.parent() == Some(reference.as_path()) {
            return Err("provide separate reference and candidate paths".into());
        }
        layouts.push(input);
    }
    match source {
        Source::Flat(_) => {
            let bytes = crate::cli::managed::read_artifact(path, "reference grant export", 64)?;
            Ok(source.read_export(Some(scope), day, None, |_, _| Ok(&bytes))?)
        }
        Source::Directory { .. } => {
            let files = super::CompareConnector::read_directory(path, &layouts)?;
            Ok(source.parse_directory(&files, scope, day)?)
        }
    }
}

fn show_export(ui: &mut Terminal<'_>, counts: &ExportSummary) -> Result<()> {
    writeln!(
        ui.out,
        "{} | subscription assignments: {} | export authorities: {} | subscriptions: {}",
        schema::FORMAT,
        counts.assignments,
        counts.authorities,
        counts.subscriptions
    )?;
    for (issue, count) in &counts.blocked {
        writeln!(ui.out, "  {count}  Review: {}", issue.reason())?;
    }
    Ok(())
}

fn show_export_comparison(
    ui: &mut Terminal<'_>,
    reference: &ExportSummary,
    candidate: &ExportSummary,
    changed_authorities: usize,
) -> Result<()> {
    write!(ui.out, "Reference: ")?;
    show_export(ui, reference)?;
    write!(ui.out, "Candidate: ")?;
    show_export(ui, candidate)?;
    writeln!(
        ui.out,
        "Changed authorities across all subscriptions: {changed_authorities}"
    )?;
    Ok(())
}

fn preflight(
    ui: &mut Terminal<'_>,
    scope: Scope<'_>,
    day: Date,
    expected: usize,
    source: Source,
    reference: Option<GrantReference>,
    json: bool,
) -> Result<ExitCode> {
    if day > crate::people::today() {
        return Err("use a non-future export date".into());
    }
    let mut size = 0;
    let grants = source.read_export(Some(scope), day, None, |path, _| {
        let bytes = crate::cli::managed::read_artifact(path, "grant export", 64)
            .map_err(|_| "expected a readable grant export of at most 64 MiB")?;
        size += bytes.len();
        if size > 64 * 1024 * 1024 {
            return Err("the complete grant export must fit within 64 MiB");
        }
        Ok(bytes)
    })?;
    let passed = if let Some(GrantReference {
        path,
        earlier: Some((date, count)),
    }) = reference
    {
        let history = read_reference(&path, &source, scope, date)?
            .compare_later_export(&grants, scope, count, expected)?;
        if json {
            writeln!(ui.out, "{}", history.json())?;
        } else {
            writeln!(ui.out, "Grant history: {date} to {day} UTC")?;
            show_export_comparison(
                ui,
                &history.reference,
                &history.candidate,
                history.changed_authorities,
            )?;
            let changes = &history.changes;
            writeln!(
                ui.out,
                "Email and license pairs: {} added | {} removed | {} changed routes or blockers | {} switched sources\n\
                 ID comparisons: {} unblocked pairs | changed IDs (may overlap): {} authority, {} grant, {} user",
                changes.added,
                changes.removed,
                changes.routes,
                changes.sources,
                changes.ids_compared,
                changes.authority_ids,
                changes.grant_ids,
                changes.user_ids
            )?;
        }
        history.passed()
    } else if let Some(reference) = reference {
        let comparison = read_reference(&reference.path, &source, scope, day)?
            .compare_export(&grants, scope, expected)?;
        if json {
            writeln!(ui.out, "{}", comparison.json())?;
        } else {
            show_export_comparison(
                ui,
                &comparison.reference,
                &comparison.candidate,
                comparison.changed_authorities,
            )?;
        }
        comparison.passed()
    } else {
        let counts = grants.preflight(scope, expected)?;
        if json {
            writeln!(ui.out, "{}", serde_json::to_string(&counts)?)?;
        } else {
            show_export(ui, &counts)?;
        }
        counts.blocked.is_empty()
    };
    if !json {
        writeln!(
            ui.out,
            "Export only. The owner must still check coverage and run `seatwise app ownership PROFILE` against the original inventory."
        )?;
    }
    Ok(if passed {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(3)
    })
}

#[test]
fn guided_grant_preflight_checks_a_bound_export_and_can_cancel_before_reading() {
    let session = |answers: &str| {
        let mut input = answers.as_bytes();
        let mut out = Vec::new();
        guided(&mut Terminal {
            input: Some(&mut input),
            out: &mut out,
            color: false,
        })
        .unwrap();
        String::from_utf8(out).unwrap()
    };
    let prompts = ":check\ncustom\nworkshop\n2026-01-31\n4\n";
    let cancelled = session(&format!("{prompts}missing.csv\n\ny\n\n"));
    assert!(!cancelled.contains("subscription assignments:"));
    let checked = session(&format!(
        "{prompts}examples/connector.grants.csv\n\ny\ndemo-team\n"
    ));
    assert!(checked.contains("subscription assignments: 4"));
    assert!(!checked.contains('@') && !checked.contains("app-9"));
    let cancelled =
        session(":compare\ncustom\nworkshop\n2026-01-31\n4\nmissing.csv\n\ny\ndemo-team\n\n");
    assert!(cancelled.contains("Separate trusted reference CSV:"));
    assert!(!cancelled.contains("subscription assignments:"));
    let directory = session(
        ":compare\ncustom\nstudio\n2026-01-31\n2\nroles.csv\nmembers.csv\nlinks.csv\nflat.csv\nn\n\n",
    );
    assert!(directory.contains("assignments.csv, memberships.csv, group-links.csv, flat.csv"));
    let cancelled = session(":provider\n2026-01-31\nmissing.toml\npin\nmissing.json\npin\n\n");
    assert!(cancelled.contains("Candidate report JSON:"));
    assert!(!cancelled.contains("Provider comparison:"));
    let cancelled =
        session(":drift\n2026-01-31\n2026-02-01\nmissing.toml\npin\nmissing.json\npin\n\n");
    assert!(cancelled.contains("Later candidate UTC date"));
    assert!(cancelled.contains("Candidate report JSON:"));
    assert!(!cancelled.contains("Provider history:"));
    let later = ":history\ncustom\nworkshop\n2026-02-01\n4\nmissing.csv\n\ny\ndemo-team\n";
    for last in ["\n", "2026-01-31\n\n", "2026-01-31\n4\n\n"] {
        let cancelled = session(&format!("{later}{last}"));
        assert!(cancelled.contains("Earlier reference UTC date"));
        assert!(!cancelled.contains("Grant history:"));
    }
}

pub(super) enum Check<'a> {
    Owners(bool),
    SavedDirect,
    SavedGroups,
    Entra(&'a Path, &'a Path),
    EntraGroups(&'a Path, &'a Path),
    Okta(&'a Path, &'a Path),
    OktaGroups(&'a Path, &'a Path),
}

pub(super) fn guided_ownership(ui: &mut Terminal<'_>, entries: &[(String, Profile)]) -> Result<()> {
    let Some(choice) = eligible_profile(
        ui,
        entries,
        &[
            ("*", "All profiles, including unconfigured subscriptions"),
            (":saved", "Saved direct check"),
            (":saved-groups", "Saved group check"),
            (":entra", "Separate Entra app roles"),
            (":entra-groups", "Separate Entra groups"),
            (":okta", "Separate Okta app users"),
            (":okta-groups", "Separate Okta groups"),
            (":entra-read", "Collect direct Entra assignments"),
            (":okta-read", "Collect direct Okta assignments"),
        ],
        |p| p.grants.is_some(),
        "No independent grants. Choose 10, setting 11 to configure assignment evidence.",
    )?
    else {
        return Ok(());
    };
    match choice.as_str() {
        ":okta-read" => directory_reader::guided(ui, directory_reader::Provider::Okta, entries),
        ":entra-read" => directory_reader::guided(ui, directory_reader::Provider::Entra, entries),
        ":saved" | ":saved-groups" => {
            let direct = choice == ":saved";
            let Some(key) = eligible_profile(
                ui,
                entries,
                &[],
                |p| {
                    if direct {
                        p.direct_check.is_some()
                    } else {
                        p.group_check.is_some()
                    }
                },
                if direct {
                    "No saved direct checks. Configure direct_check first."
                } else {
                    "No saved group checks. Configure group_check first."
                },
            )?
            else {
                return Ok(());
            };
            guided_check(
                ui,
                &key,
                if direct {
                    Check::SavedDirect
                } else {
                    Check::SavedGroups
                },
            )
        }
        ":entra" | ":entra-groups" | ":okta" | ":okta-groups" => {
            guided_provider(ui, entries, &choice)
        }
        "*" => {
            if !entries.iter().any(|(_, p)| p.policy.is_some()) {
                writeln!(
                    ui.out,
                    "Connect a mapped profile first. Check Figma separately with its provider workflow."
                )?;
                return Ok(());
            }
            if entries
                .iter()
                .any(|(_, p)| p.grants.is_some() && p.inventory_source().is_none())
            {
                writeln!(
                    ui.out,
                    "Ownership check not started. Save an inventory for each profile with grants (10, setting 1)."
                )?;
                return Ok(());
            }
            let records = confirm_records(ui)?;
            let _ = super::portfolio::ownership_all(ui, false, records)?;
            Ok(())
        }
        key => {
            let records = confirm_records(ui)?;
            guided_check(ui, key, Check::Owners(records))
        }
    }
}

fn confirm_records(ui: &mut Terminal<'_>) -> Result<bool> {
    ui.confirm("Show CSV record numbers for unresolved assignments?", false)
}

fn guided_provider(
    ui: &mut Terminal<'_>,
    entries: &[(String, Profile)],
    choice: &str,
) -> Result<()> {
    let (owner, groups, message, report) = match choice {
        ":okta-groups" => (
            Owner::Okta,
            true,
            "Dedicated static Okta groups only. Include all assignments, members and linked app users.",
            "Complete Okta groups JSON:",
        ),
        ":entra-groups" => (
            Owner::Entra,
            true,
            "Dedicated static Entra groups only. Include all app assignments and direct members.",
            "Complete Entra groups JSON:",
        ),
        ":entra" => (
            Owner::Entra,
            false,
            "Direct user grants only. Use saved Graph evidence, not Microsoft 365 licenses.",
            "Complete Entra app roles JSON:",
        ),
        ":okta" => (
            Owner::Okta,
            false,
            "Direct, synchronized app users only. Use a minimized export without credentials.",
            "Complete Okta app users JSON:",
        ),
        _ => return Err("unknown directory comparison".into()),
    };
    let Some(key) = eligible_profile(
        ui,
        entries,
        &[],
        |p| {
            DirectoryCheck::comparable(p)
                && p.policy
                    .as_ref()
                    .is_some_and(|policy| policy.owner == Owner::Hybrid || policy.owner == owner)
                && if groups {
                    p.direct_check.is_none()
                } else {
                    p.group_check.is_none()
                }
        },
        "No compatible profiles. Check the account, owner, directory grants and direct or group settings.",
    )?
    else {
        return Ok(());
    };
    let map = if owner == Owner::Okta {
        "Reviewed Okta profile map TOML:"
    } else {
        "Reviewed role map TOML:"
    };
    ui.step(&format!("{message} Enter cancels."))?;
    let Some([map, report]) = handoff::prompt_artifacts(ui, [map, report])? else {
        return Ok(());
    };
    let (map, report) = (Path::new(&map), Path::new(&report));
    let check = match choice {
        ":entra" => Check::Entra(map, report),
        ":entra-groups" => Check::EntraGroups(map, report),
        ":okta-groups" => Check::OktaGroups(map, report),
        ":okta" => Check::Okta(map, report),
        _ => return Err("unknown directory comparison".into()),
    };
    guided_check(ui, &key, check)
}

fn guided_check(ui: &mut Terminal<'_>, key: &str, check: Check<'_>) -> Result<()> {
    let profile = super::load(key)?;
    let input = if profile.inventory_source().is_none() {
        let Some(csv) =
            super::prompt_file(ui, "One-time inventory CSV path (Enter to cancel):", None)?
        else {
            return Ok(());
        };
        let Some(date) = crate::cli::prompt_export_date(ui, true)? else {
            return Ok(());
        };
        Some((csv, date))
    } else {
        None
    };
    let (path, date) = input.unzip();
    let _ = super::ownership(ui, profile, path.as_deref(), date, false, check)?;
    Ok(())
}

#[derive(Serialize)]
#[serde(untagged)]
pub(super) enum Comparison {
    Entra(EntraRoles),
    EntraGroups(EntraGroupComparison),
    Okta(OktaUsers),
    OktaGroups(OktaGroupComparison),
}

impl From<DirectComparison> for Comparison {
    fn from(value: DirectComparison) -> Self {
        match value {
            DirectComparison::Entra(c) => Self::Entra(c),
            DirectComparison::Okta(c) => Self::Okta(c),
        }
    }
}

impl From<GroupComparison> for Comparison {
    fn from(value: GroupComparison) -> Self {
        match value {
            GroupComparison::Entra(c) => Self::EntraGroups(c),
            GroupComparison::Okta(c) => Self::OktaGroups(c),
        }
    }
}

impl Comparison {
    pub(super) fn show(
        &self,
        ui: &mut Terminal<'_>,
        profile: &Profile,
        date: Date,
        json: bool,
    ) -> Result<ExitCode> {
        let (kind, label, reconciled) = match self {
            Self::Entra(c) => (
                "entra_role_comparison",
                "Direct Entra app roles",
                c.reconciled(),
            ),
            Self::EntraGroups(c) => (
                "entra_group_comparison",
                "Entra group assignments",
                c.reconciled(),
            ),
            Self::Okta(c) => (
                "okta_user_comparison",
                "Direct Okta app users",
                c.reconciled(),
            ),
            Self::OktaGroups(c) => (
                "okta_group_comparison",
                "Okta group assignments",
                c.reconciled(),
            ),
        };
        if json {
            let report = json!({
                "kind":kind, "version":1, "application":profile.application,
                "workspace":profile.workspace, "as_of":date.to_string(),
                "reconciled":reconciled, "counts":self,
            });
            writeln!(ui.out, "{report}")?;
        } else {
            writeln!(
                ui.out,
                "{} / {} | {date} UTC | {label}",
                profile.application, profile.workspace
            )?;
            match self {
                Self::Entra(c) => writeln!(
                    ui.out,
                    "{} matched | {} replaced | {} different role | {} missing from Graph | {} unexpected in Graph",
                    c.matched, c.replaced, c.different_role, c.missing, c.unexpected
                )?,
                Self::EntraGroups(c) => writeln!(
                    ui.out,
                    "{} matched | {} different group | {} different role | {} missing users | {} unexpected users | {} missing groups | {} unexpected groups",
                    c.matched,
                    c.different_group,
                    c.different_role,
                    c.missing,
                    c.unexpected,
                    c.missing_groups,
                    c.unexpected_groups
                )?,
                Self::Okta(c) => writeln!(
                    ui.out,
                    "{} matched | {} different account | {} different tier | {} missing from Okta | {} unexpected in Okta",
                    c.matched, c.different_account, c.different_tier, c.missing, c.unexpected
                )?,
                Self::OktaGroups(c) => writeln!(
                    ui.out,
                    "{} matched | {} different account | {} different group | {} different tier | {} missing users | {} unexpected users | {} missing groups | {} unexpected groups",
                    c.matched,
                    c.different_account,
                    c.different_group,
                    c.different_tier,
                    c.missing,
                    c.unexpected,
                    c.missing_groups,
                    c.unexpected_groups
                )?,
            }
            let (delay, comparison) = match self {
                Self::Entra(_) => ("replication", "Role comparison"),
                Self::EntraGroups(_) => ("replication", "Group and role comparison"),
                Self::Okta(_) => ("synchronization", "Account and tier comparison"),
                Self::OktaGroups(_) => ("synchronization", "Group, account and tier comparison"),
            };
            if !reconciled {
                writeln!(
                    ui.out,
                    "Assignments need review. Check {delay} and collect fresh exports."
                )?;
            }
            writeln!(
                ui.out,
                "{comparison} only. No proof of effective access, license cost or permission to change."
            )?;
        }
        Ok(if reconciled {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        })
    }
}

pub(super) fn show_comparison(
    ui: &mut Terminal<'_>,
    label: &str,
    date: Date,
    counts: &Ownership,
    records: Option<&OwnershipRecords>,
) -> Result<()> {
    writeln!(
        ui.out,
        "{label} | {date} UTC | {} inventory assignments",
        counts.inventory
    )?;
    for (owner, routes) in &counts.matched {
        for (kind, count) in routes {
            writeln!(ui.out, "  {count}  {owner:?} / {kind:?}")?;
        }
    }
    for (issue, count) in &counts.blocked {
        writeln!(ui.out, "  {count}  Review: {}", issue.reason())?;
    }
    if counts.grant_only > 0 {
        writeln!(
            ui.out,
            "  {}  Grant-only assignments. Reconcile the inventory before auditing.",
            counts.grant_only
        )?;
    }
    if let Some(records) = records.filter(|_| !counts.reconciled()) {
        show_records(ui, records)?;
    }
    Ok(())
}

fn show_records(ui: &mut Terminal<'_>, records: &OwnershipRecords) -> Result<()> {
    let location = |source: GrantRecord| match source {
        GrantRecord::Flat { grant } => format!("grant {grant}"),
        GrantRecord::Directory {
            assignment,
            membership,
        } => {
            format!("assignment {assignment}, membership {membership}")
        }
    };
    writeln!(
        ui.out,
        "CSV records (header = 1). First matching source only; check all related rows."
    )?;
    for row in &records.blocked {
        let source = row
            .source
            .map(location)
            .unwrap_or_else(|| "no grant".to_owned());
        writeln!(
            ui.out,
            "  Inventory {} | {source} | {}",
            row.inventory,
            row.reason.reason()
        )?;
    }
    for &source in &records.grant_only {
        writeln!(ui.out, "  Absent from inventory | {}", location(source))?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Exports {
    authorities: Option<(Date, Authorities)>,
    files: BTreeMap<PathBuf, [u8; 32]>,
    delivering: bool,
}

impl Exports {
    pub(super) fn for_delivery() -> Self {
        Self {
            delivering: true,
            ..Self::default()
        }
    }

    pub(super) fn audit(
        &mut self,
        profile: &Profile,
        date: Date,
        inventory: &[u8],
        digest: &mut ReviewId,
        checks: Option<&mut ScheduleChecks>,
    ) -> Result<Option<Grants>> {
        let Some(grants) = self.read(profile, date, Some(digest))? else {
            return Ok(None);
        };
        let provider = profile.require_directory(&grants, inventory, |path, kind| {
            self.dependency(path, Some(kind), Some(digest))
        })?;
        if let Some(checks) = checks {
            checks.observe_provider(date, provider)?;
        }
        Ok(Some(match &profile.access_checks {
            Some(path) => {
                let checks =
                    read_grant_file(path, profile.grant_inbox.as_deref(), date, |path, kind| {
                        self.dependency(path, kind, Some(digest))
                    })?;
                grants.with_access_checks(checks.as_slice())?
            }
            None => grants,
        }))
    }

    pub(super) fn require_directory(
        &mut self,
        profile: &Profile,
        grants: &Grants,
        inventory: &[u8],
    ) -> Result<()> {
        profile.require_directory(grants, inventory, |path, kind| {
            self.dependency(path, Some(kind), None)
        })?;
        Ok(())
    }

    pub(super) fn dependency(
        &mut self,
        path: &Path,
        kind: Option<DirectoryFile>,
        digest: Option<&mut ReviewId>,
    ) -> std::result::Result<Vec<u8>, &'static str> {
        let input = match kind {
            Some(kind) => {
                let limit = match kind {
                    DirectoryFile::Map => 1,
                    DirectoryFile::Report => 16,
                    DirectoryFile::DatedGrant => {
                        let invalid = "expected regular grant CSVs in a trusted YYYY-MM-DD folder for the inventory date";
                        let day = path.parent().ok_or(invalid)?;
                        let root = day.parent().ok_or(invalid)?;
                        for dir in [root, day] {
                            crate::cli::activity::trusted_inbox(dir).map_err(|_| invalid)?;
                        }
                        if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
                            return Err(invalid);
                        }
                        64
                    }
                    DirectoryFile::DatedReport => {
                        let dir = path.parent().ok_or("missing report inbox")?;
                        if crate::cli::activity::trusted_inbox(dir).is_err()
                            || !path.symlink_metadata().is_ok_and(|m| m.is_file())
                        {
                            return Err(
                                "expected a regular assignments-YYYY-MM-DD.json in the trusted report inbox for the inventory date",
                            );
                        }
                        16
                    }
                };
                crate::cli::managed::read_artifact(path, "directory assignment evidence", limit)
                    .map_err(|_| match kind {
                        DirectoryFile::DatedGrant => "check dated grant CSVs (up to 64 MiB each)",
                        _ => "check directory assignment evidence (map up to 1 MiB, report up to 16 MiB)",
                    })?
            }
            None => crate::cli::managed::read_evidence(path, "assignment dependency export")
                .map_err(|_| "check assignment dependency exports (up to 64 MiB each)")?,
        };
        let hash: [u8; 32] = Sha256::digest(&input).into();
        if *self.files.entry(path.to_owned()).or_insert(hash) != hash {
            return Err("assignment dependency export changed during the operation");
        }
        if let Some(id) = digest {
            id.dependency(hash);
        }
        Ok(input)
    }

    pub(super) fn read(
        &mut self,
        profile: &Profile,
        date: Date,
        digest: Option<&mut ReviewId>,
    ) -> Result<Option<Grants>> {
        let grants = profile
            .grants
            .as_ref()
            .map(|source| {
                let mut digest = digest;
                source.read_export(
                    Some(profile.scope()),
                    date,
                    profile.grant_inbox.as_deref(),
                    |path, kind| self.dependency(path, kind, digest.as_deref_mut()),
                )
            })
            .transpose()?;
        // A subscription without a published inventory uses the day under
        // review. Don't reuse that choice for a different inventory day.
        let index = match &mut self.authorities {
            Some((day, index)) if *day == date => index,
            _ => {
                let mut index = Authorities::default();
                let delivery = self.delivering && profile.grant_inbox.is_some();
                for other in other_sources(profile, date, delivery)? {
                    let mut read = |day| {
                        other
                            .source
                            .read_export(None, day, other.inbox.as_deref(), |path, kind| {
                                self.dependency(path, kind, None)
                            })
                    };
                    let active = read(other.day)?;
                    if let Some(selected) = grants.as_ref().filter(|_| other.advancing) {
                        index.record_delivery(selected, &active, || read(date))?;
                    } else {
                        index.record(&active);
                    }
                }
                &mut self.authorities.insert((date, index)).1
            }
        };
        index.check(profile.scope(), grants.as_ref())?;
        if let Some(g) = &grants {
            index.record(g);
        }
        Ok(grants)
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct CoverageSource {
    source: Source,
    inbox: Option<PathBuf>,
    day: Date,
    advancing: bool,
}

fn other_sources(
    selected: &Profile,
    date: Date,
    delivering: bool,
) -> Result<BTreeSet<CoverageSource>> {
    #[derive(Deserialize)]
    struct Binding {
        grants: Option<Source>,
        grant_inbox: Option<PathBuf>,
    }
    let mut sources = BTreeSet::new();
    let mut malformed = false;
    for key in profile_keys(Path::new(ROOT))? {
        let text = crate::artifact::read_settings(&path(&key)?)
            .map_err(|e| format!("cannot read grant settings for profile {key}: {e}"))?;
        let binding = match toml::from_str::<Binding>(&text) {
            Ok(binding) => binding,
            // A filtered, declaration-only audit does not require unrelated
            // profiles to load. A malformed grant in valid TOML is still fatal.
            Err(_)
                if selected.grants.is_none() && toml::from_str::<toml::Table>(&text).is_err() =>
            {
                malformed = true;
                continue;
            }
            Err(_) => return Err(format!("invalid grant settings for profile {key}").into()),
        };
        let mut day = date;
        let mut advancing = false;
        let same = binding.grants == selected.grants && binding.grant_inbox == selected.grant_inbox;
        if binding.grant_inbox.is_some() {
            let other = Profile::parse(&key, &text)?;
            if same
                && other.application == selected.application
                && other.workspace == selected.workspace
            {
                continue;
            }
            day = other.coverage_day(date, |dir| {
                crate::cli::activity::latest_delivery(dir, crate::people::today())
                    .map(|delivery| delivery.map(|(_, day)| day))
                    .map_err(|_| "cannot determine the inventory date for grant coverage")
            })?;
            advancing = delivering && other.inbox.is_some() && day < date;
        }
        if let Some(source) = binding.grants.filter(|_| !same || day != date) {
            sources.insert(CoverageSource {
                source,
                inbox: binding.grant_inbox,
                day,
                advancing,
            });
        }
    }
    if malformed {
        if !sources.is_empty() {
            return Err("invalid profile TOML; cannot establish grant coverage".into());
        }
        eprintln!("seatwise: invalid unselected profile TOML; ownership is declaration-only");
    }
    Ok(sources)
}
