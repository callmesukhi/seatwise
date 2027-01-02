//! Validate a single completed export before exposing it to scheduled readers.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use jiff::civil::Date;
use sha2::{Digest, Sha256};

use super::{
    Coverage, Finding, Inventory, Profile, ReportDetails, Result, SUMMARY_LIMIT_MIB,
    ScheduleChecks, ScheduleGuard, Summary, Terminal, collect, parse_date, profiles, read_artifact,
    summary_guard,
};
use crate::apps::portfolio::{MappedPin, SchedulePins};
use crate::cli::{
    activity::{latest_delivery, trusted_inbox},
    write_private_file_as,
};
use crate::people::{delivery_date, fresh_export, today};

const STAGE: &str = ".seatwise-delivery.tmp";
const COUNT_MISMATCH: &str = "inventory counts changed; verify the complete roster before delivery";

/// Review and publish a completed local inventory.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
pub struct Options {
    /// Local profile with its own saved delivery directory.
    profile: String,
    /// Complete audit-ready CSV outside the inbox, not a raw activity report.
    #[arg(long)]
    csv: PathBuf,
    /// Actual UTC inventory date (today or yesterday). Never overwrites a delivery.
    #[arg(long, value_parser = parse_date)]
    as_of: Date,
    /// Check the complete delivery and show a pin without writing or reserving a file.
    #[arg(long)]
    check_only: bool,
    /// Print the aggregate delivery check as JSON. Requires --check-only.
    #[arg(long, requires = "check_only")]
    json: bool,
    #[command(flatten)]
    population: Population,
    /// Require the reviewed CSV, audit inputs, population checks and local destination to match.
    #[arg(long, value_name = "SHA256")]
    expect_delivery_pin: Option<String>,
}

// Keep the command descriptions on the variants that flatten these arguments.
#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[group(id = "population")]
pub struct Population {
    /// Match the portfolio scope and this subscription's counts against a trusted audit --all summary.
    #[arg(long, value_name = "JSON")]
    expect_counts_from: Option<PathBuf>,
    /// Show a private assignment pin for this subscription. Requires --check-only and verified IDs.
    #[arg(long, requires = "check_only", conflicts_with = "expect_roster_pin")]
    show_roster_pin: bool,
    /// Require this subscription's assignments to match a separately reviewed roster.
    #[arg(long, value_name = "SHA256")]
    expect_roster_pin: Option<String>,
}

pub(in crate::cli::apps) struct Reference {
    guard: ScheduleGuard,
    pub(in crate::cli::apps) digest: [u8; 32],
}

impl Population {
    pub(in crate::cli::apps) const NONE: Self = Self {
        expect_counts_from: None,
        show_roster_pin: false,
        expect_roster_pin: None,
    };

    pub(in crate::cli::apps) fn capture_only(&self) -> bool {
        self.show_roster_pin
    }

    pub(in crate::cli::apps) fn prompt(
        ui: &mut Terminal<'_>,
        choice: &str,
    ) -> Result<Option<Self>> {
        let (counts, roster) = match choice {
            "y" | "yes" | ":deliver" => return Ok(Some(Self::NONE)),
            ":counts" => (true, false),
            ":roster" => (false, true),
            ":both" => (true, true),
            _ => return Err("unknown delivery option".into()),
        };
        let mut population = Self::NONE;
        if counts {
            let Some(path) = super::super::prompt_file(
                ui,
                "Trusted audit --all summary JSON for scope and counts (Enter to cancel):",
                None,
            )?
            else {
                return Ok(None);
            };
            population.expect_counts_from = Some(path);
        }
        if roster {
            loop {
                let pin = ui.prompt("Reviewed roster pin for this subscription, :show for preview only (Enter to cancel):")?;
                if pin.is_empty() {
                    return Ok(None);
                }
                if pin == ":show" {
                    population.show_roster_pin = true;
                    break;
                }
                if crate::valid_pin(&pin) {
                    population.expect_roster_pin = Some(pin);
                    break;
                }
                writeln!(ui.out, "Use 64 lowercase hexadecimal characters.")?;
            }
        }
        Ok(Some(population))
    }

    pub(in crate::cli::apps) fn validate(&self, check_only: bool, deliver: bool) -> Result<()> {
        if !check_only && !deliver && self != &Self::NONE {
            return Err("population checks require --check-only or --deliver".into());
        }
        if self.show_roster_pin && (!check_only || self.expect_roster_pin.is_some()) {
            return Err(
                "use --show-roster-pin only with --check-only and no expected roster pin".into(),
            );
        }
        if self
            .expect_roster_pin
            .as_deref()
            .is_some_and(|pin| !crate::valid_pin(pin))
        {
            return Err("expected a 64-character lowercase hexadecimal roster pin".into());
        }
        Ok(())
    }

    pub(in crate::cli::apps) fn reference(
        &self,
        entries: &[(String, Profile)],
        delivery: Option<(&Path, Date)>,
    ) -> Result<Option<Reference>> {
        let Some(path) = self.expect_counts_from.as_deref() else {
            return Ok(None);
        };
        check_input(path, delivery)?;
        let bytes = read_artifact(path, "expected portfolio summary", SUMMARY_LIMIT_MIB)?;
        let guard = summary_guard(&bytes, true, today(), entries)?;
        if !guard.scope.matches() {
            return Err("portfolio scope changed; verify subscriptions before delivery".into());
        }
        Ok(Some(Reference {
            guard,
            digest: Sha256::digest(bytes).into(),
        }))
    }

    pub(in crate::cli::apps) fn preflight_reference(
        &self,
        key: &str,
        p: &Profile,
    ) -> Result<Option<Reference>> {
        if self.expect_counts_from.is_none() {
            return Ok(None);
        }
        let entries = profiles()?;
        let (_, current) = entries
            .iter()
            .find(|(k, _)| k == key)
            .ok_or("unknown profile")?;
        super::super::check_collection_profile(Some(p), current)?;
        self.reference(&entries, None)
    }

    fn pin_roster(&self) -> bool {
        self.show_roster_pin || self.expect_roster_pin.is_some()
    }

    fn checks(&self, figma: bool) -> std::result::Result<ScheduleChecks, &'static str> {
        if !self.pin_roster() {
            return Ok(ScheduleChecks::default());
        }
        ScheduleChecks::new(
            false,
            SchedulePins {
                mapped: (!figma).then_some(MappedPin::Assignments(None)),
                figma: figma.then_some(None),
                settings: None,
            },
        )
    }

    fn compare(
        &self,
        checks: &ScheduleChecks,
    ) -> std::result::Result<Option<String>, &'static str> {
        let pin = self.pin_roster().then(|| checks.roster_pin()).transpose()?;
        if self.expect_roster_pin.is_some() && self.expect_roster_pin != pin {
            return Err("roster pin mismatch; verify assignments before delivery");
        }
        Ok(pin)
    }

    pub(in crate::cli::apps) fn check_mapped(
        &self,
        profile: &Profile,
        rows: &[Finding],
        reference: Option<&Reference>,
    ) -> std::result::Result<Option<String>, &'static str> {
        if reference.is_some_and(|r| {
            r.guard
                .counts_differ(&profile.application, &profile.workspace, [rows.len(), 0, 0])
        }) {
            return Err(COUNT_MISMATCH);
        }
        if !self.pin_roster() {
            return Ok(None);
        }
        let policy = profile.policy.as_ref().ok_or("expected a mapped policy")?;
        let mut checks = self.checks(false)?;
        checks.observe(profile.scope(), &policy.plan, rows, None);
        self.compare(&checks)
    }

    pub(in crate::cli::apps) fn display(
        &self,
        ui: &mut Terminal<'_>,
        pin: Option<&str>,
    ) -> Result<()> {
        if self.expect_counts_from.is_some() {
            writeln!(
                ui.out,
                "Portfolio scope and this subscription's counts match."
            )?;
        }
        if let Some(pin) = pin {
            if self.show_roster_pin {
                writeln!(
                    ui.out,
                    "Roster pin: {pin}\nVerify independently before reusing this pin with :roster or --expect-roster-pin."
                )?;
            } else {
                writeln!(ui.out, "Reviewed roster matches.")?;
            }
        }
        Ok(())
    }
}

// Pickup treats even a malformed people-*.csv name as a delivery error.
pub(in crate::cli::apps) fn check_export(path: &Path) -> Result<()> {
    if !path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|name| !matches!(delivery_date(&name.to_ascii_lowercase()), Ok(None)))
    {
        return Ok(());
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .canonicalize()?;
    for (_, p) in profiles()? {
        if let Some(dir) = p.inbox {
            if dir.try_exists()? && dir.canonicalize()? == parent {
                return Err("people-*.csv is reserved for inbox delivery. Export outside the inbox or explicitly deliver a completed inventory.".into());
            }
        }
    }
    Ok(())
}

pub(in crate::cli::apps) fn guided(ui: &mut Terminal<'_>, key: &str) -> Result<()> {
    let csv = loop {
        let Some(csv) = super::super::prompt_file(
            ui,
            "Completed inventory CSV outside the inbox (Enter to cancel):",
            None,
        )?
        else {
            return Ok(());
        };
        if csv.extension().is_some_and(|ext| ext == "csv") {
            break csv;
        }
        writeln!(ui.out, "Supply a completed .csv inventory.")?;
    };
    let date = loop {
        let Some(date) = crate::cli::prompt_export_date(ui, true)? else {
            return Ok(());
        };
        if fresh_export(date, today()) {
            break date;
        }
        writeln!(
            ui.out,
            "Deliver only an actual export from today or yesterday UTC."
        )?;
    };
    let choice = loop {
        let answer = ui.prompt(
            "Check the inventory and inbox without writing a file? [y/N] Or :counts, :roster or :both for extra checks:",
        )?;
        let answer = answer.to_ascii_lowercase();
        match answer.as_str() {
            "" | "n" | "no" => return Ok(()),
            "y" | "yes" | ":counts" | ":roster" | ":both" => break answer,
            _ => writeln!(ui.out, "Enter y, n, :counts, :roster or :both.")?,
        }
    };
    let Some(population) = Population::prompt(ui, &choice)? else {
        return Ok(());
    };
    let mut options = Options {
        profile: key.to_owned(),
        csv,
        as_of: date,
        check_only: true,
        json: false,
        population,
        expect_delivery_pin: None,
    };
    if options.population.capture_only() {
        return options.run(ui);
    }
    let pin = {
        let checked = options.check()?;
        checked.preview(ui, &options)?;
        checked.pin
    };
    if ui.confirm(
        "Recheck and publish the full private inventory for scheduled audits?",
        false,
    )? {
        options.expect_delivery_pin = Some(pin);
        options.check_only = false;
        options.run(ui)?;
    } else {
        writeln!(ui.out, "Cancelled. No delivery made.")?;
    }
    Ok(())
}

impl Options {
    pub(in crate::cli::apps) fn run(&self, ui: &mut Terminal<'_>) -> Result<()> {
        let checked = self.check()?;
        if self.check_only {
            return checked.preview(ui, self);
        }
        writeln!(ui.out, "{}", checked.publish(&self.profile)?)?;
        Ok(())
    }

    fn check(&self) -> Result<Checked> {
        self.population.validate(self.check_only, true)?;
        if self.json && !self.check_only {
            return Err("--json requires --check-only".into());
        }
        if self
            .expect_delivery_pin
            .as_deref()
            .is_some_and(|pin| !crate::valid_pin(pin))
        {
            return Err("expected a 64-character lowercase hexadecimal delivery pin".into());
        }
        if !self.csv.extension().is_some_and(|ext| ext == "csv") {
            return Err("supply a completed .csv inventory".into());
        }
        let checked = check(
            &self.profile,
            self.as_of,
            &[&self.csv],
            &self.population,
            |_, _, _| Ok(fs::read(&self.csv).map_err(|_| "cannot read completed inventory")?),
        )?;
        if self
            .expect_delivery_pin
            .as_ref()
            .is_some_and(|pin| pin != &checked.pin)
        {
            return Err(
                "delivery pin mismatch; recheck the inventory, audit evidence, population checks and inbox".into(),
            );
        }
        Ok(checked)
    }
}

fn check_input(path: &Path, delivery: Option<(&Path, Date)>) -> Result<()> {
    if !path
        .symlink_metadata()
        .map_err(|_| "cannot inspect delivery input; check the file and permissions")?
        .is_file()
    {
        return Err("use regular input files, not links".into());
    }
    if let Some((inbox, as_of)) = delivery {
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or("invalid delivery input filename")?;
        if delivery_date(name)?.is_some_and(|stamp| stamp != as_of) {
            return Err("the delivery filename must match the UTC export date".into());
        }
        if path.canonicalize()?.starts_with(inbox) {
            return Err("prepare all inputs outside the delivery directory".into());
        }
    }
    Ok(())
}

pub(in crate::cli::apps) fn destination<'a>(
    key: &str,
    as_of: Date,
    sources: &[&Path],
    entries: &'a [(String, Profile)],
) -> Result<(&'a Profile, PathBuf, Coverage)> {
    let date = today();
    if !fresh_export(as_of, date) {
        return Err("deliver only an actual export from today or yesterday UTC".into());
    }
    let (_, profile) = entries
        .iter()
        .find(|(k, _)| k == key)
        .ok_or("unknown profile")?;
    let inbox = profile
        .inbox
        .as_deref()
        .ok_or("configure a dedicated inbox first with `seatwise app edit PROFILE` (setting 1)")?;
    let inbox = trusted_inbox(inbox)?.canonicalize()?;
    if entries
        .iter()
        .filter_map(|(_, p)| p.grant_inbox.as_ref())
        .any(|root| root.canonicalize().is_ok_and(|path| path == inbox))
    {
        return Err("use separate grant and inventory inboxes".into());
    }
    for source in sources {
        check_input(source, Some((&inbox, as_of)))?;
    }
    let filename = format!("people-{as_of}.csv");
    let mut coverage = Coverage {
        grants: super::super::grants::Exports::for_delivery(),
        ..Coverage::default()
    };
    for (_, p) in entries.iter().filter(|(k, _)| k != key) {
        if let Some(dir) = &p.inbox {
            if dir.canonicalize()? == inbox {
                return Err("each subscription needs a separate inbox".into());
            }
        }
        if reserves_csv(p, &inbox, &filename)? {
            return Err("delivery would supply another profile's saved CSV".into());
        }
        if profile.scope().shares_edition_account(p.scope()) {
            coverage.check_sibling_edition(p, as_of)?;
        }
    }
    match inbox.join(STAGE).symlink_metadata() {
        Ok(_) => {
            return Err(
                "delivery staging file already exists; check for an interrupted delivery".into(),
            );
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    check_latest(&inbox, as_of, date)?;
    Ok((profile, inbox, coverage))
}

pub(in crate::cli::apps) fn reserves_csv(
    p: &Profile,
    directory: &Path,
    name: &str,
) -> Result<bool> {
    let Some(path) = p.csv.as_ref().filter(|path| {
        path.file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
    }) else {
        return Ok(false);
    };
    let parent = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent.canonicalize()? == directory)
}

fn check_latest(inbox: &Path, as_of: Date, now: Date) -> Result<()> {
    if latest_delivery(inbox, now)?.is_some_and(|(_, d)| d >= as_of) {
        return Err("a delivery for the same day or a newer day already exists".into());
    }
    Ok(())
}

pub(in crate::cli::apps) fn publish(
    key: &str,
    as_of: Date,
    sources: &[&Path],
    population: &Population,
    prepare: impl FnOnce(&Profile, &Path, Option<[u8; 32]>) -> Result<Vec<u8>>,
) -> Result<String> {
    check(key, as_of, sources, population, prepare)?.publish(key)
}

struct Checked {
    inbox: PathBuf,
    inventory: Inventory,
    summary: Summary,
    pin: String,
    roster_pin: Option<String>,
}

fn check(
    key: &str,
    as_of: Date,
    sources: &[&Path],
    population: &Population,
    prepare: impl FnOnce(&Profile, &Path, Option<[u8; 32]>) -> Result<Vec<u8>>,
) -> Result<Checked> {
    let entries = profiles()?;
    let (profile, inbox, mut coverage) = destination(key, as_of, sources, &entries)?;
    let reference = population.reference(&entries, Some((&inbox, as_of)))?;
    coverage.checks = population.checks(profile.config.is_some())?;
    let inventory = Inventory {
        path: inbox.join(format!("people-{as_of}.csv")),
        as_of,
        bytes: prepare(profile, &inbox, reference.as_ref().map(|r| r.digest))?,
    };
    if profile.policy.is_some() {
        profile.check_mapped_headers(&inventory.bytes)?;
    }
    let (entry, review_id) = collect(
        (key, profile),
        &mut coverage,
        &inventory,
        None,
        ReportDetails::Summary,
    )
    .map_err(|_| {
        if profile.direct_check.is_some() {
            "inventory check failed; check the completed CSV with `seatwise app ownership PROFILE --saved-direct --csv INVENTORY --as-of YYYY-MM-DD` and audit it privately"
        } else if profile.group_check.is_some() {
            "inventory check failed; check the completed CSV with `seatwise app ownership PROFILE --saved-groups --csv INVENTORY --as-of YYYY-MM-DD` and audit it privately"
        } else if matches!(coverage.subscriptions.required_import(profile.scope()), Ok(Some(_))) {
            "inventory check failed; check the required native format with `seatwise app list --setup` and reconcile same-day users across editions"
        } else {
            "inventory check failed; audit the CSV privately with this profile and date"
        }
    })?;
    if entry.summary.quarantined != 0 {
        return Err("resolve quarantined People records before delivery".into());
    }
    if reference
        .as_ref()
        .is_some_and(|r| r.guard.count_mismatch(&entry.summary))
    {
        return Err(COUNT_MISMATCH.into());
    }
    let roster_pin = population.compare(&coverage.checks)?;
    // The review ID binds the evaluated inputs, not the resolved local inbox.
    let mut digest = Sha256::new();
    digest.update(b"seatwise-delivery-v1\0");
    digest.update(key);
    digest.update([0]);
    digest.update(review_id);
    digest.update(inbox.as_os_str().as_encoded_bytes());
    let mut pin = digest.finalize();
    if reference.is_some() || roster_pin.is_some() {
        // A guarded preview cannot be published with either check dropped.
        let mut guarded = Sha256::new();
        guarded.update(b"seatwise-delivery-v2\0");
        guarded.update(pin);
        guarded.update([reference.is_some() as u8, roster_pin.is_some() as u8]);
        if let Some(reference) = reference {
            guarded.update(reference.digest);
        }
        if let Some(roster) = &roster_pin {
            guarded.update(roster);
        }
        pin = guarded.finalize();
    }
    Ok(Checked {
        inbox,
        inventory,
        summary: entry.summary,
        pin: crate::hex_digest(pin),
        roster_pin,
    })
}

impl Checked {
    fn preview(&self, ui: &mut Terminal<'_>, options: &Options) -> Result<()> {
        let key = &options.profile;
        let s = &self.summary;
        let counts = options.population.expect_counts_from.is_some();
        if options.json {
            let mut report = serde_json::json!({
                "kind": "inventory_delivery_check", "version": 1, "profile": key,
                "as_of": s.as_of, "audited": s.audited, "excluded": s.excluded,
                "changes": s.changes, "reviews": s.reviews, "keeps": s.keeps,
                "activity_gaps": s.activity_gaps, "delivery_pin": self.pin,
            });
            if counts || self.roster_pin.is_some() {
                report["version"] = 2.into();
                report["counts_checked"] = counts.into();
                report["roster_checked"] = options.population.expect_roster_pin.is_some().into();
                report["roster_pin"] = if options.population.show_roster_pin {
                    serde_json::json!(self.roster_pin)
                } else {
                    serde_json::Value::Null
                };
            }
            writeln!(ui.out, "{report}")?;
        } else {
            writeln!(
                ui.out,
                "Delivery check for {key} | {} UTC | {} audited, {} excluded | {}",
                s.as_of,
                s.audited,
                s.excluded,
                super::super::decision_counts(s.changes, s.reviews, s.keeps)
            )?;
            if s.activity_gaps {
                writeln!(ui.out, "Incomplete activity coverage.")?;
            }
            options.population.display(ui, self.roster_pin.as_deref())?;
            writeln!(
                ui.out,
                "Delivery pin: {}\nNo delivery made. Verify the full roster independently.",
                self.pin
            )?;
        }
        Ok(())
    }

    fn publish(self, key: &str) -> Result<String> {
        let Self {
            inbox,
            inventory,
            summary,
            ..
        } = self;
        let as_of = inventory.as_of;
        // Reserve one writer per inbox. Pickup ignores the staging name, and the
        // hard link publishes exactly the checked bytes without replacing a file.
        let stage = inbox.join(STAGE);
        write_private_file_as(&stage, "delivery staging", STAGE, |mut file| {
            file.write_all(&inventory.bytes)?;
            file.sync_all()?;
            drop(file);
            let now = today();
            if !fresh_export(as_of, now) {
                return Err("export expired during delivery".into());
            }
            check_latest(&inbox, as_of, now)?;
            fs::hard_link(&stage, &inventory.path)
                .map_err(|e| format!("cannot publish delivery without overwriting: {e}"))?;
            Ok(())
        })?;
        fs::remove_file(stage)
            .map_err(|e| format!("delivered, but cannot remove staging file: {e}"))?;
        Ok(format!(
            "Delivered people-{as_of}.csv for {key}: {} audited, {} excluded. Run `seatwise app check --all` before scheduling. No licenses changed.",
            summary.audited, summary.excluded
        ))
    }
}
