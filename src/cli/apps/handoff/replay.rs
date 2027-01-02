//! Reproduce archived comparisons without loading today's profiles or credentials.

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use serde::Serialize;

use super::{Result, Terminal, check_directory, prompt_artifacts, read_artifact, today};
use crate::apps::middleware::receiver::ReceiverJournal;
use crate::apps::verification::{
    GroupOverlap, Outcomes, ProviderEvidence, ProviderHandoff, ProviderReplay, Replay,
    ReplaySummary,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Args)]
struct ProviderInputs {
    /// Original Okta or Entra map for checked group or direct routing.
    #[arg(long, value_name = "TOML", requires_all = ["directory_observed", "before_directory",
        "before_app", "provider_map_sha256", "before_provider", "before_provider_sha256",
        "after_provider", "after_provider_sha256"])]
    provider_map: Option<PathBuf>,
    /// Independently reviewed lowercase digest of the provider map.
    #[arg(long, value_name = "SHA256", requires = "provider_map")]
    provider_map_sha256: Option<String>,
    /// Independent provider report from capture day, before the downgrade.
    #[arg(long, value_name = "JSON", requires = "provider_map")]
    before_provider: Option<PathBuf>,
    /// Retained lowercase digest of the pre-change provider report.
    #[arg(long, value_name = "SHA256", requires = "provider_map")]
    before_provider_sha256: Option<String>,
    /// Independent provider report from the final observation day.
    #[arg(long, value_name = "JSON", requires = "provider_map")]
    after_provider: Option<PathBuf>,
    /// Retained lowercase digest of the final provider report.
    #[arg(long, value_name = "SHA256", requires = "provider_map")]
    after_provider_sha256: Option<String>,
    /// Also require the original provider handoff SHA-256 binding the routing, map and pre-change report.
    #[arg(long, value_name = "SHA256", requires = "provider_map")]
    provider_handoff_sha256: Option<String>,
}

impl ProviderInputs {
    fn check(
        &self,
        replay: &Replay,
        summary: ReplaySummary,
        review_sha256: &str,
    ) -> Result<ProviderReplay> {
        let (
            Some(map),
            Some(map_sha256),
            Some(before),
            Some(before_sha256),
            Some(after),
            Some(after_sha256),
        ) = (
            &self.provider_map,
            &self.provider_map_sha256,
            &self.before_provider,
            &self.before_provider_sha256,
            &self.after_provider,
            &self.after_provider_sha256,
        )
        else {
            return Err(
                "supply the provider map, both provider reports and their three digests".into(),
            );
        };
        let evidence = ProviderEvidence {
            map: &read_artifact(map, "provider map", 1)?,
            map_sha256,
            before: &read_artifact(before, "pre-change provider report", 16)?,
            before_sha256,
            after: &read_artifact(after, "post-change provider report", 16)?,
            after_sha256,
        };
        if let Some(handoff_sha256) = &self.provider_handoff_sha256 {
            ProviderHandoff {
                review_sha256: review_sha256.to_owned(),
                handoff_sha256: handoff_sha256.clone(),
            }
            .check_binding(&evidence)?;
        }
        Ok(replay.with_provider(summary, evidence)?)
    }
}

/// Historical, read-only comparison inputs. No date or scope overrides.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("routing_pin").args(["group_review_sha256", "direct_review_sha256", "journal_sha256"])))]
pub struct Options {
    /// Original manual worklist, bundle or private workflow request.
    #[arg(long)]
    worklist: PathBuf,
    /// Private pre-change assignment snapshot.
    #[arg(long)]
    snapshot: PathBuf,
    /// SHA-256 recorded independently when the snapshot was saved.
    #[arg(long)]
    snapshot_sha256: String,
    /// Original v3-v8 comparison JSON from verify --snapshot.
    #[arg(long)]
    receipt: PathBuf,
    /// SHA-256 recorded independently when the receipt was saved.
    #[arg(long)]
    receipt_sha256: String,
    /// Exact original CSV, or directory of PROFILE.csv files for a portfolio.
    #[arg(long)]
    observed: PathBuf,
    /// Exact original independent directory observations (required for v7 and v8 only).
    #[arg(long, value_name = "JSON", conflicts_with_all = ["middleware_observed", "middleware_sha256", "route", "route_sha256"])]
    directory_observed: Option<PathBuf>,
    /// Reproduce checked v2 routing using the independently saved Group review SHA-256.
    #[arg(long, requires_all = ["directory_observed", "before_app", "before_directory"], value_name = "SHA256")]
    group_review_sha256: Option<String>,
    /// Reproduce checked in-place routing using the saved Direct review SHA-256.
    #[arg(long, requires_all = ["directory_observed", "before_app", "before_directory"],
        conflicts_with_all = ["overlap_sha256", "overlap_app", "overlap_directory"], value_name = "SHA256")]
    direct_review_sha256: Option<String>,
    /// Original pre-change application CSV from checked routing or the workflow receiver.
    #[arg(long, requires = "routing_pin", value_name = "CSV")]
    before_app: Option<PathBuf>,
    /// Exact directory JSON used when exporting checked routing.
    #[arg(
        long,
        requires = "routing_pin",
        conflicts_with = "journal_sha256",
        value_name = "JSON"
    )]
    before_directory: Option<PathBuf>,
    /// Independently saved digest of the intermediate group checkpoint.
    #[arg(long, requires_all = ["group_review_sha256", "overlap_app", "overlap_directory"], value_name = "SHA256")]
    overlap_sha256: Option<String>,
    /// Exact intermediate application CSV from the overlap check.
    #[arg(long, requires = "overlap_sha256", value_name = "CSV")]
    overlap_app: Option<PathBuf>,
    /// Exact intermediate directory JSON from the overlap check.
    #[arg(long, requires = "overlap_sha256", value_name = "JSON")]
    overlap_directory: Option<PathBuf>,
    #[command(flatten)]
    provider: ProviderInputs,
    /// Independent workflow grant observations for a whole-inventory middleware receipt.
    #[arg(long, requires = "middleware_sha256", value_name = "JSON")]
    middleware_observed: Option<PathBuf>,
    /// Separately retained digest of the workflow observations, not the simulation.
    #[arg(long, requires = "middleware_observed", value_name = "SHA256")]
    middleware_sha256: Option<String>,
    /// Original receiver route for a single submitted assignment (v6 only).
    #[arg(long, requires_all = ["middleware_observed", "route_sha256"], value_name = "JSON")]
    route: Option<PathBuf>,
    /// Independent SHA-256 of the receiver route, not the submission.
    #[arg(long, requires = "route", value_name = "SHA256")]
    route_sha256: Option<String>,
    /// Reproduce a completed local workflow receiver journal (v6 receipt only).
    #[arg(long, requires_all = ["route", "journal_sha256", "before_app", "before_grants", "after_grants"], value_name = "JSONL")]
    receiver_journal: Option<PathBuf>,
    /// Independent digest of the complete private receiver journal.
    #[arg(long, requires = "receiver_journal", value_name = "SHA256")]
    journal_sha256: Option<String>,
    /// Original complete bound-flat grant export before the workflow change.
    #[arg(long, requires = "receiver_journal", value_name = "CSV")]
    before_grants: Option<PathBuf>,
    /// Original complete bound-flat grant export after the workflow change.
    #[arg(long, requires = "receiver_journal", value_name = "CSV")]
    after_grants: Option<PathBuf>,
    /// Print only historical dates, scope and grouped assignment counts.
    #[arg(long)]
    json: bool,
}

impl Options {
    fn check_directory_evidence(&self, replay: &Replay) -> Result<()> {
        let overlap = match (
            &self.overlap_sha256,
            &self.overlap_app,
            &self.overlap_directory,
        ) {
            (Some(pin), Some(app), Some(directory)) => Some((pin, app, directory)),
            (None, None, None) => None,
            _ => return Err("supply both overlap exports and the checkpoint digest".into()),
        };
        let (pin, app, directory) = match (
            &self.group_review_sha256,
            &self.direct_review_sha256,
            &self.before_app,
            &self.before_directory,
        ) {
            (None, Some(pin), Some(app), Some(directory))
                if self.directory_observed.is_some() && overlap.is_none() =>
            {
                return Ok(replay.check_direct_pin(
                    &read_artifact(app, "pre-change application observations", 64)?,
                    &read_artifact(directory, "pre-change directory observations", 16)?,
                    pin,
                )?);
            }
            (Some(pin), None, Some(app), Some(directory)) if self.directory_observed.is_some() => {
                (pin, app, directory)
            }
            (None, None, None, None) if overlap.is_none() => return Ok(()),
            _ => {
                return Err("supply both pre-change exports, one review digest and post-change directory observations".into());
            }
        };
        let before_app = read_artifact(app, "pre-change application observations", 64)?;
        let before_directory = read_artifact(directory, "pre-change directory observations", 16)?;
        if let Some((digest, csv, json)) = overlap {
            replay.check_overlap_pin(
                GroupOverlap {
                    before_app: &before_app,
                    before_directory: &before_directory,
                    review_sha256: pin,
                    overlap_app: &read_artifact(csv, "overlap application observations", 64)?,
                    overlap_directory: &read_artifact(json, "overlap directory observations", 16)?,
                },
                digest,
            )?;
        } else {
            replay.check_review_pin(&before_app, &before_directory, pin)?;
        }
        Ok(())
    }

    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        let replay = Replay::parse_pinned(
            &read_artifact(&self.snapshot, "assignment snapshot", 64)?,
            &self.snapshot_sha256,
            &read_artifact(&self.worklist, "original worklist", 64)?,
            &read_artifact(&self.receipt, "comparison receipt", 64)?,
            &self.receipt_sha256,
            today(),
        )?;
        let receiver = match (
            &self.receiver_journal,
            &self.journal_sha256,
            &self.before_grants,
            &self.after_grants,
        ) {
            (None, None, None, None) => {
                self.check_directory_evidence(&replay)?;
                None
            }
            (Some(file), Some(pin), Some(before), Some(after))
                if self.route.is_some() && self.middleware_observed.is_some()
                    && self.directory_observed.is_none() => {
                let app = self.before_app.as_ref().ok_or("supply --before-app for receiver replay")?;
                Some((file, pin, app, before, after))
            }
            _ => return Err("receiver replay requires a pinned journal, route, workflow observations and both grant exports".into()),
        };
        let checked = self.group_review_sha256.is_some();
        let direct = self.direct_review_sha256.is_some();
        let overlap = self.overlap_sha256.is_some();
        let provider = self.provider != ProviderInputs::default();
        if provider
            && (!(checked || direct) || self.directory_observed.is_none() || receiver.is_some())
        {
            return Err("provider reports require checked group or direct routing".into());
        }
        let (summary, middleware, exact) =
            match (&self.middleware_observed, &self.middleware_sha256) {
                (Some(path), Some(pin)) if !replay.is_portfolio() => {
                    let effective =
                        read_artifact(&self.observed, "original effective-access CSV", 64)?;
                    let workflow = read_artifact(path, "middleware observations", 16)?;
                    let both = match (&self.route, &self.route_sha256, receiver) {
                        (
                            Some(file),
                            Some(hash),
                            Some((journal, journal_sha256, app, before, after)),
                        ) => replay.check_receiver(
                            &effective,
                            &workflow,
                            pin,
                            &read_artifact(file, "workflow route", 1)?,
                            hash,
                            ReceiverJournal {
                                journal: &read_artifact(journal, "receiver journal", 129)?,
                                journal_sha256,
                                before_app: &read_artifact(
                                    app,
                                    "pre-change application observations",
                                    64,
                                )?,
                                before_grants: &read_artifact(before, "pre-change grants", 64)?,
                                after_grants: &read_artifact(after, "post-change grants", 64)?,
                            },
                        )?,
                        (Some(file), Some(hash), None) => replay.check_with_route(
                            &effective,
                            &workflow,
                            pin,
                            &read_artifact(file, "workflow route", 1)?,
                            hash,
                        )?,
                        (None, None, None) => {
                            replay.check_with_middleware(&effective, &workflow, pin)?
                        }
                        _ => return Err("supply both workflow route options".into()),
                    };
                    let exact = both.exact_match();
                    (both.effective, Some(both.middleware), exact)
                }
                (None, None) => {
                    if replay.is_portfolio() {
                        let expected = replay.profiles().map(|key| format!("{key}.csv")).collect();
                        check_directory(&self.observed, &expected)?;
                    }
                    let directory = self
                        .directory_observed
                        .as_ref()
                        .map(|path| read_artifact(path, "directory observations", 16))
                        .transpose()?;
                    let result = replay.check_with(directory.as_deref(), |key| {
                        let path = if replay.is_portfolio() {
                            self.observed.join(format!("{key}.csv"))
                        } else {
                            self.observed.clone()
                        };
                        read_artifact(&path, "original effective-access CSV", 64)
                            .map_err(|e| e.to_string())
                    })?;
                    let exact = result.needs_review == 0;
                    (result, None, exact)
                }
                _ => {
                    return Err(
                        "supply both middleware options for a single workflow receipt".into(),
                    );
                }
            };
        let handoff = self.provider.provider_handoff_sha256.is_some();
        let (summary, provider, exact) = if provider {
            let pin = self
                .group_review_sha256
                .as_deref()
                .or(self.direct_review_sha256.as_deref())
                .ok_or("missing checked routing digest")?;
            let result = self.provider.check(&replay, summary, pin)?;
            let exact = result.exact_match();
            (
                result.effective,
                Some((result.before_provider, result.after_provider)),
                exact,
            )
        } else {
            (summary, None, exact)
        };
        if self.json {
            if let Some((before, after)) = &provider {
                let mut report = serde_json::json!({
                    "kind": "historical_receipt_replay", "version": if handoff { 9 } else { 8 }, "exact_match": exact,
                    "effective": summary, "before_provider": before, "after_provider": after,
                });
                let key = if direct {
                    "checked_direct_review"
                } else {
                    "checked_group_review"
                };
                report[key] = true.into();
                if handoff {
                    report["checked_provider_handoff"] = true.into();
                }
                if overlap {
                    report["checked_group_overlap"] = true.into();
                }
                writeln!(ui.out, "{report}")?;
            } else if let Some(grants) = &middleware {
                let version = if receiver.is_some() {
                    7
                } else if self.route.is_some() {
                    3
                } else {
                    2
                };
                let mut report = serde_json::json!({
                    "kind": "historical_receipt_replay", "version": version, "exact_match": exact,
                    "effective": summary, "middleware": grants,
                });
                if receiver.is_some() {
                    report["checked_receiver_journal"] = true.into();
                }
                writeln!(ui.out, "{report}")?;
            } else {
                #[derive(Serialize)]
                struct Report<'a> {
                    kind: &'static str,
                    version: u8,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    checked_group_review: Option<bool>,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    checked_group_overlap: Option<bool>,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    checked_direct_review: Option<bool>,
                    #[serde(flatten)]
                    summary: &'a ReplaySummary,
                }
                let report = Report {
                    kind: "historical_receipt_replay",
                    version: if direct {
                        6
                    } else if overlap {
                        5
                    } else if checked {
                        4
                    } else {
                        1
                    },
                    checked_group_review: checked.then_some(true),
                    checked_group_overlap: overlap.then_some(true),
                    checked_direct_review: direct.then_some(true),
                    summary: &summary,
                };
                writeln!(ui.out, "{}", serde_json::to_string(&report)?)?;
            }
        } else {
            writeln!(
                ui.out,
                "Reproduced receipt v{} from {} UTC | {} matched | {} need review",
                summary.receipt_version,
                summary.observed_date,
                summary.matched,
                summary.needs_review
            )?;
            for (app, counts) in &summary.applications {
                display(ui, app, "selected", &counts.selected)?;
                if let Some(other) = &counts.unselected {
                    display(ui, app, "unselected", other)?;
                }
            }
            if checked || direct {
                writeln!(
                    ui.out,
                    "Reproduced checked routing from both pre-change exports."
                )?;
            }
            if overlap {
                writeln!(
                    ui.out,
                    "Reproduced the intermediate overlap checkpoint, not an approval."
                )?;
            }
            if self.directory_observed.is_some() {
                writeln!(
                    ui.out,
                    "Each match requires both application access and directory grants."
                )?;
            }
            if let Some((before, after)) = &provider {
                if handoff {
                    writeln!(
                        ui.out,
                        "Reproduced the provider handoff from the checked routing, map and pre-change report."
                    )?;
                }
                super::super::grants::display_provider(ui, "before", before)?;
                super::super::grants::display_provider(ui, "after", after)?;
                let verdict = if exact {
                    "all evidence agrees"
                } else {
                    "needs review"
                };
                writeln!(ui.out, "Combined result: {verdict}.")?;
            }
            if summary.coverage == crate::apps::verification::Coverage::Selection {
                writeln!(
                    ui.out,
                    "Selection only. Other assignments were not counted."
                )?;
            }
            if let Some(grants) = middleware {
                if self.route.is_some() {
                    writeln!(ui.out, "Compared against the pinned receiver route.")?;
                }
                if receiver.is_some() {
                    writeln!(
                        ui.out,
                        "Reproduced the completed receiver journal and the full grant transition."
                    )?;
                }
                writeln!(
                    ui.out,
                    "Middleware grants: {} matched | {} differ | {} incomplete | {} unexpected effects",
                    grants.matched, grants.differs, grants.incomplete, grants.unexpected
                )?;
            }
            writeln!(
                ui.out,
                "Historical evidence only. Not current access, proof of execution or savings."
            )?;
        }
        Ok(if exact {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(3)
        })
    }
}

fn display(ui: &mut Terminal<'_>, app: &str, scope: &str, c: &Outcomes) -> Result<()> {
    writeln!(
        ui.out,
        "{app} / {scope}: {} matched | {} differ | {} incomplete | {} require access review",
        c.matched, c.differs, c.incomplete, c.access_review
    )?;
    Ok(())
}

pub(super) enum Evidence {
    Application,
    Directory,
    CheckedDirectory,
    CheckedDirect,
    ProviderGroups,
    ProviderDirect,
    Overlap,
    Grants,
    Route,
    Receiver,
}

pub(super) fn guided(ui: &mut Terminal<'_>, evidence: Evidence) -> Result<()> {
    ui.step("Replay historical evidence only. Use independently saved digests. Enter cancels.")?;
    let prompts = [
        "Original worklist or workflow request JSON:",
        "Original assignment snapshot JSON:",
        "Snapshot SHA-256:",
        "Original comparison receipt JSON:",
        "Receipt SHA-256:",
        "Original observation CSV or portfolio observation directory:",
    ];
    let Some(answers) = prompt_artifacts(ui, prompts)? else {
        return Ok(());
    };
    let [
        worklist,
        snapshot,
        snapshot_sha256,
        receipt,
        receipt_sha256,
        observed,
    ] = answers;
    let directory_observed = if matches!(
        evidence,
        Evidence::Directory
            | Evidence::CheckedDirectory
            | Evidence::CheckedDirect
            | Evidence::ProviderGroups
            | Evidence::ProviderDirect
            | Evidence::Overlap
    ) {
        let path = ui.prompt("Original directory observations JSON:")?;
        if path.is_empty() {
            return Ok(());
        }
        Some(path.into())
    } else {
        None
    };
    let (group_review_sha256, direct_review_sha256, before_app, before_directory) = if matches!(
        evidence,
        Evidence::CheckedDirectory
            | Evidence::CheckedDirect
            | Evidence::ProviderGroups
            | Evidence::ProviderDirect
            | Evidence::Overlap
    ) {
        let direct = matches!(evidence, Evidence::CheckedDirect | Evidence::ProviderDirect);
        let Some([pin, csv, json]) = prompt_artifacts(
            ui,
            [
                if direct {
                    "Independent Direct review SHA-256:"
                } else {
                    "Independent Group review SHA-256 from checked routing (v2):"
                },
                "Original pre-change application CSV:",
                "Original pre-change directory JSON:",
            ],
        )?
        else {
            return Ok(());
        };
        let (group, personal) = if direct {
            (None, Some(pin))
        } else {
            (Some(pin), None)
        };
        (group, personal, Some(csv.into()), Some(json.into()))
    } else {
        (None, None, None, None)
    };
    let (overlap_sha256, overlap_app, overlap_directory) = if matches!(evidence, Evidence::Overlap)
    {
        let Some([pin, csv, json]) = prompt_artifacts(
            ui,
            [
                "Independent Group overlap SHA-256:",
                "Original overlap application CSV:",
                "Original overlap directory JSON:",
            ],
        )?
        else {
            return Ok(());
        };
        (Some(pin), Some(csv.into()), Some(json.into()))
    } else {
        (None, None, None)
    };
    let (middleware_observed, middleware_sha256) = if matches!(
        evidence,
        Evidence::Grants | Evidence::Route | Evidence::Receiver
    ) {
        let path = ui.prompt("Independent middleware grant observations JSON (not a dry run):")?;
        if path.is_empty() {
            return Ok(());
        }
        let pin = ui.prompt("Middleware observations SHA-256:")?;
        if pin.is_empty() {
            return Ok(());
        }
        (Some(path.into()), Some(pin))
    } else {
        (None, None)
    };
    let (route, route_sha256) = if matches!(evidence, Evidence::Route | Evidence::Receiver) {
        let path = ui.prompt("Archived receiver route JSON:")?;
        if path.is_empty() {
            return Ok(());
        }
        let pin = ui.prompt("Receiver route SHA-256:")?;
        if pin.is_empty() {
            return Ok(());
        }
        (Some(path.into()), Some(pin))
    } else {
        (None, None)
    };
    let mut options = Options {
        worklist: worklist.into(),
        snapshot: snapshot.into(),
        snapshot_sha256,
        receipt: receipt.into(),
        receipt_sha256,
        observed: observed.into(),
        directory_observed,
        group_review_sha256,
        direct_review_sha256,
        before_app,
        before_directory,
        overlap_sha256,
        overlap_app,
        overlap_directory,
        provider: ProviderInputs::default(),
        middleware_observed,
        middleware_sha256,
        route,
        route_sha256,
        receiver_journal: None,
        journal_sha256: None,
        before_grants: None,
        after_grants: None,
        json: false,
    };
    if matches!(
        evidence,
        Evidence::ProviderGroups | Evidence::ProviderDirect
    ) {
        let map = ui.prompt(
            "Archived Okta or Entra map TOML (:handoff to require the provider handoff SHA-256):",
        )?;
        if map.is_empty() {
            return Ok(());
        }
        let (map, handoff) = if map == ":handoff" {
            let Some([pin, path]) = prompt_artifacts(
                ui,
                [
                    "Independent provider handoff SHA-256:",
                    "Archived Okta or Entra map TOML:",
                ],
            )?
            else {
                return Ok(());
            };
            (path, Some(pin))
        } else {
            (map, None)
        };
        let Some([map_pin, before, before_pin, after, after_pin]) = prompt_artifacts(
            ui,
            [
                "Independently reviewed provider map SHA-256:",
                "Pre-change provider report JSON from capture day:",
                "Pre-change provider report SHA-256:",
                "Post-change provider report JSON from the receipt date:",
                "Post-change provider report SHA-256:",
            ],
        )?
        else {
            return Ok(());
        };
        options.provider = ProviderInputs {
            provider_handoff_sha256: handoff,
            provider_map: Some(map.into()),
            provider_map_sha256: Some(map_pin),
            before_provider: Some(before.into()),
            before_provider_sha256: Some(before_pin),
            after_provider: Some(after.into()),
            after_provider_sha256: Some(after_pin),
        };
    }
    if matches!(evidence, Evidence::Receiver) {
        let Some([file, pin, app, before, after]) = prompt_artifacts(
            ui,
            [
                "Original completed receiver journal JSONL:",
                "Independent journal SHA-256:",
                "Original pre-change application CSV:",
                "Original pre-change bound-flat CSV:",
                "Original post-change bound-flat CSV:",
            ],
        )?
        else {
            return Ok(());
        };
        options.receiver_journal = Some(file.into());
        options.journal_sha256 = Some(pin);
        options.before_app = Some(app.into());
        options.before_grants = Some(before.into());
        options.after_grants = Some(after.into());
    }
    if options.run(ui)? != ExitCode::SUCCESS {
        writeln!(
            ui.out,
            "Investigate the unresolved outcomes. Do not retry a change from this receipt."
        )?;
    }
    Ok(())
}
