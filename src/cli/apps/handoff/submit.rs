//! Explicit delivery to a trusted local queue. The receiver owns final approval and execution.

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Args;
use jiff::civil::Date;
use sha2::{Digest, Sha256};

use super::{Result, Terminal, decisions, middleware, read_artifact, today, verification_entries};
use crate::apps::verification::snapshot::{encode, parse_worklist};
use crate::cli::apps::portfolio;
use crate::cli::{activity::trusted_inbox, write_private_file_as};
use crate::hex_digest;

const ROUTE: &str = "seatwise-route.json";
const RESERVED: &str = "workflow submission already reserved or queued; reconcile with the receiver before any further action";

pub(in crate::cli::apps) fn guided(ui: &mut Terminal<'_>) -> Result<()> {
    ui.step(
        "Preview one local middleware handoff. Use independently retained digests. Enter cancels.",
    )?;
    let prompts = [
        "Profile with one accepted assignment:",
        "Original proposal-only portfolio JSON:",
        "Complete returned decision sheet JSON:",
        "Original private workflow request JSON:",
        "Original workflow simulation JSON:",
        "Decision-bound middleware snapshot JSON:",
        "Snapshot SHA-256:",
        "Private local outbox containing seatwise-route.json:",
        "Receiver route SHA-256:",
    ];
    let mut answers = prompts.map(|_| String::new());
    for (prompt, answer) in prompts.into_iter().zip(&mut answers) {
        *answer = ui.prompt(prompt)?;
        if answer.is_empty() {
            return Ok(());
        }
    }
    let [
        app,
        from,
        decisions,
        worklist,
        dry_run,
        snapshot,
        snapshot_sha256,
        outbox,
        route_sha256,
    ] = answers;
    let options = Options {
        app,
        from: from.into(),
        decisions: decisions.into(),
        worklist: worklist.into(),
        dry_run: dry_run.into(),
        snapshot: snapshot.into(),
        snapshot_sha256,
        outbox: outbox.into(),
        route_sha256,
        hold_figma: ui.confirm(
            "Does the audit include Figma to recheck and hold unchanged?",
            false,
        )?,
        send: false,
    };
    let preview = options.prepare()?;
    write!(ui.out, "{}", preview.summary)?;
    if ui.confirm(
        "Show private IDs and review this request for local submission?",
        false,
    )? {
        options.confirm(ui, preview)?;
    } else {
        writeln!(ui.out, "Nothing queued.")?;
    }
    Ok(())
}

/// Check a single same-day request without workspace access or execution.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct Check {
    /// Receiver's request-<id>.json, not a hidden reservation.
    #[arg(long)]
    submission: PathBuf,
    /// Submission digest confirmed with the sender outside the queue.
    #[arg(long, value_name = "SHA256")]
    submission_sha256: String,
    /// Original private request reviewed for simulation.
    #[arg(long)]
    worklist: PathBuf,
    /// Independently retained request digest.
    #[arg(long, value_name = "SHA256")]
    worklist_sha256: String,
    /// Exact original route supplied by the workflow owner.
    #[arg(long)]
    route: PathBuf,
    /// Independently retained route digest.
    #[arg(long, value_name = "SHA256")]
    route_sha256: String,
    /// Independently retained decision-bound snapshot digest.
    #[arg(long, value_name = "SHA256")]
    snapshot_sha256: String,
    /// Also check today's complete, independent bound-flat grant export.
    #[arg(long, value_name = "CSV", requires = "current_grants_sha256")]
    current_grants: Option<PathBuf>,
    /// Independently retained digest of the exact current grant export.
    #[arg(long, value_name = "SHA256", requires = "current_grants")]
    current_grants_sha256: Option<String>,
    /// Also compare today's effective application observations for the selected user only.
    #[arg(long, value_name = "CSV", requires_all = ["current_grants", "current_access_sha256"])]
    current_access: Option<PathBuf>,
    /// Independently retained digest of the exact application observations.
    #[arg(long, value_name = "SHA256", requires = "current_access")]
    current_access_sha256: Option<String>,
}

impl Check {
    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<ExitCode> {
        if !self.submission.symlink_metadata()?.is_file() {
            return Err("expected a regular queued file, not a link".into());
        }
        let evidence = middleware::SubmissionEvidence {
            worklist: &read_artifact(&self.worklist, "workflow request", 64)?,
            worklist_sha256: &self.worklist_sha256,
            route: &read_artifact(&self.route, "workflow route", 1)?,
            route_sha256: &self.route_sha256,
            snapshot_sha256: &self.snapshot_sha256,
        };
        let bytes = read_artifact(&self.submission, "workflow submission", 1)?;
        let day = today();
        let request = evidence.inspect(day, &bytes, &self.submission_sha256)?;
        let name = format!("request-{}.json", request.request_id());
        if self.submission.file_name() != Some(name.as_ref()) {
            return Err("expected the exact request filename for this assignment".into());
        }
        let current = match (
            &self.current_grants,
            &self.current_grants_sha256,
            &self.current_access,
            &self.current_access_sha256,
        ) {
            (None, None, None, None) => None,
            (Some(path), Some(pin), None, None) => Some((
                "Current grants",
                request.matches_grants(&read_artifact(path, "current grants", 64)?, pin)?,
            )),
            (Some(path), Some(pin), Some(access), Some(access_pin)) => Some((
                "Current grants and application observations",
                request.matches_current_access(
                    &read_artifact(path, "current grants", 64)?,
                    pin,
                    &read_artifact(access, "current access", 64)?,
                    access_pin,
                )?,
            )),
            _ => {
                return Err(
                    "provide pinned current grants before adding pinned access observations".into(),
                );
            }
        };
        if today() != day {
            return Err("UTC day changed during the check; review fresh evidence".into());
        }
        if let Some((label, matches)) = current {
            if !matches {
                writeln!(
                    ui.out,
                    "{label} do not confirm the reviewed assignment and route. Stop and reconcile with the workflow owner. No changes made."
                )?;
                return Ok(ExitCode::from(3));
            }
            writeln!(ui.out, "{label} confirm the reviewed assignment and route.")?;
        }
        writeln!(
            ui.out,
            "Submission matches today's reviewed request and receiver route. Check for duplicates, recheck current access and obtain separate approval. No changes made."
        )?;
        Ok(ExitCode::SUCCESS)
    }
}

/// One locally reviewed submission. All evidence paths are explicit.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct Options {
    /// Profile key of the one accepted assignment.
    #[arg(long)]
    app: String,
    /// Original proposal-only portfolio audit from today UTC.
    #[arg(long)]
    from: PathBuf,
    /// Complete returned decision sheet, with no pending items.
    #[arg(long)]
    decisions: PathBuf,
    /// Original middleware_review_only request.
    #[arg(long)]
    worklist: PathBuf,
    /// Original workflow simulation, not its comparison receipt.
    #[arg(long)]
    dry_run: PathBuf,
    /// Today's decision-bound middleware snapshot (v2).
    #[arg(long)]
    snapshot: PathBuf,
    /// Independently retained snapshot digest binding the request, decisions and simulation.
    #[arg(long, value_name = "SHA256")]
    snapshot_sha256: String,
    /// Dedicated private directory with the receiver's seatwise-route.json.
    #[arg(long)]
    outbox: PathBuf,
    /// Independently reviewed SHA-256 of the exact receiver route file.
    #[arg(long, value_name = "SHA256")]
    route_sha256: String,
    /// Recheck Figma but never include its assignments in a submission.
    #[arg(long)]
    hold_figma: bool,
    /// Show private routing IDs and require typed terminal confirmation to queue the request.
    #[arg(long)]
    send: bool,
}

#[derive(PartialEq)]
struct Prepared {
    dir: PathBuf,
    day: Date,
    id: String,
    bytes: Vec<u8>,
    summary: String,
}

impl Options {
    fn prepare(&self) -> Result<Prepared> {
        let day = today();
        let dir = trusted_inbox(&self.outbox)?.canonicalize()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if dir.metadata()?.permissions().mode() & 0o077 != 0 {
                return Err("use a private outbox without group or other permissions".into());
            }
        }
        let path = dir.join(ROUTE);
        if !path.symlink_metadata()?.is_file() {
            return Err("use a regular seatwise-route.json, not a link".into());
        }
        let inputs = middleware::SubmissionInputs {
            profile: &self.app,
            audit_json: &read_artifact(&self.from, "proposal audit", 64)?,
            decisions: &read_artifact(&self.decisions, "decision sheet", 64)?,
            worklist: &read_artifact(&self.worklist, "workflow request", 64)?,
            dry_run: &read_artifact(&self.dry_run, "workflow simulation", 16)?,
            snapshot: &read_artifact(&self.snapshot, "assignment snapshot", 64)?,
            snapshot_sha256: &self.snapshot_sha256,
            route: &read_artifact(&path, "workflow route", 1)?,
            route_sha256: &self.route_sha256,
            hold_figma: self.hold_figma,
        };
        let checked = inputs.bindings(day)?;
        let audit = portfolio::Portfolio::proposals(inputs.audit_json)?;
        audit.check_same_day_handoff(day, self.hold_figma)?;
        let saved = parse_worklist(inputs.worklist)?;
        let entries = verification_entries(Some(&self.app), &saved)?;
        let mut forecast = Vec::new();
        let profiles = decisions::capture_worklist(
            &mut Terminal {
                input: None,
                out: &mut forecast,
                color: false,
            },
            &audit,
            &checked.sheet,
            false,
            &saved,
            decisions::Capture::Submission(&checked.route),
        )?;
        let rebuilt = encode(
            &entries,
            profiles,
            day,
            false,
            checked.worklist_sha256,
            Some(checked.dry_run_sha256),
            Some(checked.decisions),
        )?;
        if rebuilt != inputs.snapshot {
            return Err("current assignments no longer reproduce the reviewed snapshot".into());
        }
        let summary = String::from_utf8(forecast)?;
        let (id, bytes) = checked.envelope;
        let prepared = Prepared {
            dir,
            day,
            id,
            bytes,
            summary,
        };
        prepared.check_available()?;
        Ok(prepared)
    }

    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        if self.send && ui.input.is_none() {
            return Err(
                "workflow submission requires an interactive terminal; omit --send to preview"
                    .into(),
            );
        }
        let preview = self.prepare()?;
        write!(ui.out, "{}", preview.summary)?;
        if !self.send {
            writeln!(
                ui.out,
                "Nothing queued. Use --send in a private terminal to review routing and confirm."
            )?;
            return Ok(());
        }
        self.confirm(ui, preview)
    }

    fn confirm(&self, ui: &mut Terminal<'_>, preview: Prepared) -> Result<()> {
        writeln!(
            ui.out,
            "Local outbox: {}",
            preview.dir.to_string_lossy().escape_debug()
        )?;
        let envelope: serde_json::Value = serde_json::from_slice(&preview.bytes)?;
        let route = &envelope["route"];
        for (label, value) in [
            ("Application", &route["application"]),
            ("Workspace", &route["workspace"]),
            ("Account", &route["account"]),
            ("User ID", &envelope["user_id"]),
            ("Workflow", &route["authority_id"]),
            ("Source rule", &route["grant_id"]),
            ("Destination rule", &route["target_grant_id"]),
        ] {
            writeln!(
                ui.out,
                "  {label}: {}",
                value.as_str().unwrap_or("(none)").escape_debug()
            )?;
        }
        writeln!(ui.out, "Request ID: {}", preview.id)?;
        writeln!(
            ui.out,
            "Confirm independent approval and the receiving workflow. This queues a request, not permission to apply it."
        )?;
        let confirmation = format!("SUBMIT {} 1", self.app);
        let answer = ui.read_line(&format!(
            "Type {confirmation} to submit or press Enter to cancel:"
        ))?;
        if answer
            .strip_suffix("\r\n")
            .or_else(|| answer.strip_suffix('\n'))
            != Some(&confirmation)
        {
            writeln!(ui.out, "Cancelled. Nothing queued.")?;
            return Ok(());
        }
        if self.prepare()? != preview {
            return Err("workflow inputs changed; nothing queued".into());
        }
        preview.publish()?;
        writeln!(
            ui.out,
            "Queued request-{}.json. Await independent approval and verify both application access and workflow grants. No execution confirmed.\nSubmission SHA-256: {}",
            preview.id,
            hex_digest(Sha256::digest(&preview.bytes))
        )?;
        Ok(())
    }
}

impl Prepared {
    fn reservation(&self) -> PathBuf {
        self.dir.join(format!(".seatwise-{}.reserved", self.id))
    }

    fn destination(&self) -> PathBuf {
        self.dir.join(format!("request-{}.json", self.id))
    }

    fn check_available(&self) -> Result<()> {
        if self.reservation().try_exists()? || self.destination().try_exists()? {
            return Err(RESERVED.into());
        }
        Ok(())
    }

    fn publish(&self) -> Result<()> {
        // Retain the reservation even if a consumer immediately takes the request
        // or publication has an uncertain outcome. Never retry or overwrite.
        write_private_file_as(
            &self.reservation(),
            "submission",
            "workflow reservation",
            |mut file| {
                file.write_all(&self.bytes)?;
                file.sync_all()?;
                #[cfg(unix)]
                fs::File::open(&self.dir)?.sync_all()?;
                Ok(())
            },
        )
        .map_err(|e| format!("cannot reserve submission; reconcile with the receiver: {e}"))?;
        // Publish an independent copy so consuming or editing a queue entry
        // cannot change the original reservation.
        let stage = self.dir.join(format!(".seatwise-{}.tmp", self.id));
        write_private_file_as(&stage, "submission", "workflow staging file", |mut file| {
            file.write_all(&self.bytes)?;
            file.sync_all()?;
            drop(file);
            if today() != self.day {
                return Err("UTC day changed; nothing queued".into());
            }
            fs::hard_link(&stage, self.destination())?;
            Ok(())
        })
        .map_err(|e| {
            format!(
                "cannot confirm publication; reservation retained, reconcile with the receiver: {e}"
            )
        })?;
        fs::remove_file(stage).map_err(|e| {
            format!("request queued, but staging cleanup failed; do not retry: {e}")
        })?;
        #[cfg(unix)]
        fs::File::open(&self.dir)
            .and_then(|d| d.sync_all())
            .map_err(|e| {
                format!("request published, but directory sync failed; do not retry: {e}")
            })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consuming_a_request_does_not_reopen_or_rewrite_its_reservation() {
        let dir = std::env::temp_dir().join(format!("seatwise-outbox-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let request = Prepared {
            dir: dir.clone(),
            day: today(),
            id: "a".repeat(64),
            bytes: b"original".to_vec(),
            summary: String::new(),
        };
        request.publish().unwrap();
        let file = request.destination();
        assert_eq!(fs::read(&file).unwrap(), request.bytes);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(file.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        fs::write(&file, b"taken").unwrap();
        fs::remove_file(&file).unwrap();
        assert_eq!(fs::read(request.reservation()).unwrap(), request.bytes);
        assert!(request.check_available().is_err());
        assert!(request.publish().is_err());
        assert!(!file.exists());
        fs::remove_file(request.reservation()).unwrap();
        fs::write(&file, b"raced").unwrap();
        assert!(request.publish().is_err());
        assert_eq!(fs::read(&file).unwrap(), b"raced");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
