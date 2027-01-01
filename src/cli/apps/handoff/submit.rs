//! Explicit delivery to a trusted local queue. The receiver owns final approval and execution.

use std::fs;
use std::io::Write;
use std::path::PathBuf;

use clap::Args;
use jiff::civil::Date;
use sha2::{Digest, Sha256};

use super::{Result, Terminal, decisions, middleware, read_artifact, today, verification_entries};
use crate::apps::verification::{
    Snapshot,
    snapshot::{DecisionBinding, encode, parse_worklist},
};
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
}

impl Check {
    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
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
        let id = evidence.check(today(), &bytes, &self.submission_sha256)?;
        let name = format!("request-{id}.json");
        if self.submission.file_name() != Some(name.as_ref()) {
            return Err("expected the exact request filename for this assignment".into());
        }
        writeln!(
            ui.out,
            "Submission matches today's reviewed request and receiver route. Check for duplicates, recheck current access and obtain separate approval. No changes made."
        )?;
        Ok(())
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
        let date = day.to_string();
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
        let route_bytes = read_artifact(&path, "workflow route", 1)?;
        let worklist = read_artifact(&self.worklist, "workflow request", 64)?;
        let original = read_artifact(&self.snapshot, "assignment snapshot", 64)?;
        let snapshot = Snapshot::parse_pinned(
            &original,
            &self.snapshot_sha256,
            &worklist,
            Some(&self.app),
            day,
            day,
        )?;
        let (sheet_pin, simulation_pin) = snapshot.submission_pins()?;
        let review = middleware::Review::parse(&worklist)?;
        let route = review.route(
            &route_bytes,
            &self.route_sha256,
            &self.snapshot_sha256.to_ascii_lowercase(),
            &date,
        )?;
        let simulation = middleware::Simulation {
            worklist: &worklist,
            dry_run: &read_artifact(&self.dry_run, "workflow simulation", 16)?,
            dry_run_sha256: simulation_pin,
        }
        .check(day)?;
        let (audit, sheet) = decisions::pinned_review(&self.from, &self.decisions, sheet_pin)?;
        if decisions::has_figma(&audit) != self.hold_figma {
            return Err("use --hold-figma exactly when the proposal audit includes Figma".into());
        }
        if audit.run_date != date || audit.reports.values().any(|r| r.summary.as_of != date) {
            return Err(
                "submission needs today's audit and inventories for every reviewed profile".into(),
            );
        }
        let counts = sheet.counts();
        if counts.pending != 0 || counts.accepted != 1 || counts.accepted_access_loss != 0 {
            return Err(
                "finish all decisions and accept exactly one proposal without access loss".into(),
            );
        }
        let saved = parse_worklist(&worklist)?;
        let entries = verification_entries(Some(&self.app), &saved)?;
        let mut forecast = Vec::new();
        let profiles = decisions::capture_worklist(
            &mut Terminal {
                input: None,
                out: &mut forecast,
                color: false,
            },
            &audit,
            &sheet,
            false,
            &saved,
            Some(&route),
        )?;
        let digest = hex_digest(Sha256::digest(&worklist));
        let rebuilt = encode(
            &entries,
            profiles,
            day,
            false,
            digest.clone(),
            Some(simulation),
            Some(DecisionBinding {
                audit_sha256: sheet.audit_sha256().into(),
                sheet_sha256: sheet_pin.into(),
            }),
        )?;
        if rebuilt != original {
            return Err("current assignments no longer reproduce the reviewed snapshot".into());
        }
        let (id, bytes) = review.submission(&route, &self.route_sha256, &digest)?;
        let summary = String::from_utf8(forecast)?;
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
