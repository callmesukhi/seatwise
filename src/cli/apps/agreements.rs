//! Guided local billing setup. Detach profiles before changing the reverse
//! index and bind additions afterwards. Incomplete transitions fail resolution.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use super::{
    Agreement, Agreements, Profile, ROOT, Result, Terminal, encode_settings, parse_profile,
    portfolio::Coverage, profile_keys, setup::number, wizard::backup_and_save, write_private_file,
};
use crate::apps::{contracts::Renewal, valid_key};
use crate::artifact::read_settings;

pub(in crate::cli) fn manage(ui: &mut Terminal<'_>, id: &str, members: bool) -> Result<()> {
    if ui.input.is_none() {
        return Err("managing a shared agreement requires an interactive terminal".into());
    }
    edit(ui, id, Path::new(ROOT), members)
}

fn originals(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    for key in profile_keys(root)? {
        let path = root.join(format!("{key}.toml"));
        if !path.symlink_metadata()?.is_file() {
            return Err("manage agreements only with regular profile files".into());
        }
        files.insert(key, read_settings(&path)?);
    }
    Ok(files)
}

type Members<'a> = BTreeMap<String, &'a str>;

fn select_members<'a>(
    ui: &mut Terminal<'_>,
    terms: &Agreement,
    profiles: &BTreeMap<&'a str, Profile>,
    current: &Members<'a>,
) -> Result<Option<Members<'a>>> {
    ui.step(&format!(
        "Current agreement {} / {}",
        terms.id, terms.currency
    ))?;
    show_terms(
        ui,
        terms.minimum_monthly_cents,
        terms.fixed_monthly_cents,
        terms.renewal.as_ref(),
    )?;
    show_commitment(ui, terms)?;
    let keys = ui.prompt(
        "All profile keys to share the invoice, comma-separated (- to split all, Enter to cancel):",
    )?;
    if keys.is_empty() {
        return Ok(None);
    }
    let mut selected = Members::new();
    if keys != "-" {
        new_terms(&terms.id, &keys, profiles, &mut selected)?.validate()?;
        if !selected.keys().any(|scope| current.contains_key(scope)) {
            return Err(
                "keep at least one original member or split and create a new agreement".into(),
            );
        }
        for (scope, &key) in current {
            if selected.contains_key(scope) && profiles[key].agreement.is_none() {
                return Err(format!(
                    "finish binding {key} with `seatwise contracts agreement {}` first",
                    terms.id
                )
                .into());
            }
        }
        if selected == *current {
            writeln!(ui.out, "No membership changes.")?;
            return Ok(None);
        }
    }
    Ok(Some(selected))
}

fn edit(ui: &mut Terminal<'_>, id: &str, root: &Path, change_members: bool) -> Result<()> {
    if !valid_key(id) {
        return Err("use a lowercase agreement key beginning with a letter".into());
    }
    let dir = root.join("agreements");
    if dir.try_exists()? && !dir.symlink_metadata()?.is_dir() {
        return Err("expected a regular agreements directory".into());
    }
    let path = dir.join(format!("{id}.toml"));
    let book = Agreements::read_in(root)?;
    let existing = book.terms.get(id);
    if change_members && existing.is_none() {
        return Err("choose an existing agreement to change its members".into());
    }
    let original = if existing.is_some() {
        if !path.symlink_metadata()?.is_file() {
            return Err("edit only a regular agreement file".into());
        }
        Some(read_settings(&path)?)
    } else {
        None
    };
    let files = originals(root)?;
    let mut coverage = Coverage::default();
    let mut profiles = BTreeMap::new();
    let mut members = BTreeMap::new();
    let mut interrupted = false;
    for (key, text) in &files {
        let p = parse_profile(key, text)?;
        coverage.check_subscription(&p, p.account.as_deref())?;
        let scope = format!("{}/{}", p.application, p.workspace);
        let declared = book.members.get(&scope).map(String::as_str);
        if declared == Some(id) && p.agreement.is_none() {
            // A previous run may have stopped after saving the agreement.
            interrupted = true;
            writeln!(ui.out, "Missing binding: {key} ({scope})")?;
        } else if declared == Some(id) || p.agreement.as_deref() == Some(id) {
            book.resolve(&p)?;
        }
        if declared == Some(id) {
            if change_members {
                writeln!(ui.out, "  On invoice: {key} ({scope})")?;
            }
            members.insert(scope, key.as_str());
        } else if (existing.is_none() || change_members)
            && declared.is_none()
            && p.agreement.is_none()
        {
            let Some(c) = &p.contract else { continue };
            if let Err(reason) = Agreement::check_pricing(c) {
                writeln!(ui.out, "  {key} unavailable: {reason}")?;
                continue;
            }
            if existing.is_some_and(|a| {
                a.currency != c.currency || (p.renewal.is_some() && p.renewal != a.renewal)
            }) {
                writeln!(
                    ui.out,
                    "  {key} unavailable: different currency or renewal terms"
                )?;
                continue;
            }
            writeln!(ui.out, "  Available: {key}: {scope} ({})", c.currency)?;
        } else {
            continue;
        }
        profiles.insert(key.as_str(), p);
    }
    let mut terms = if let Some(current) = existing {
        if members.len() != current.members.len() {
            return Err("restore missing member profiles before editing the agreement".into());
        }
        current.clone()
    } else {
        if profiles.len() < 2 {
            return Err("set up at least two eligible, independently priced profiles first".into());
        }
        let keys = ui.prompt("Profile keys on one invoice, comma-separated (Enter to cancel):")?;
        if keys.is_empty() {
            return Ok(());
        }
        new_terms(id, &keys, &profiles, &mut members)?
    };
    let mut departures = BTreeMap::new();
    if change_members {
        let Some(selected) = select_members(ui, &terms, &profiles, &members)? else {
            return Ok(());
        };
        if !selected.is_empty() {
            terms.members = selected.keys().cloned().collect();
            terms.validate().map_err(|_| "edit or clear the agreement quantity commitment before removing a participating subscription")?;
        }
        for (scope, key) in members {
            if selected.contains_key(&scope) {
                continue;
            }
            let profile = profiles.get_mut(key).ok_or("missing member profile")?;
            let already_detached = profile.agreement.is_none();
            ui.step(&format!(
                "Separate invoice: {key} ({scope}) / {}",
                terms.currency
            ))?;
            if !standalone(ui, profile, &terms.currency)? {
                return Ok(());
            }
            departures.insert(
                key,
                if already_detached {
                    None
                } else {
                    Some(encode_settings(profile)?)
                },
            );
        }
        members = selected;
    }
    let split = members.is_empty();
    if split {
        ui.step(&format!(
            "Retire agreement {id}. Its shared fee, floor, quantity commitment and renewal will end."
        ))?;
    } else {
        terms.validate()?;
        ui.step(&format!(
            "Agreement {id} / {} / one invoice",
            terms.currency
        ))?;
    }
    let mut updates = BTreeMap::new();
    for (scope, &key) in &members {
        let p = profiles.get_mut(key).ok_or("missing member profile")?;
        writeln!(ui.out, "  {key}: {scope}")?;
        if p.agreement.is_none() {
            let c = p.contract.as_ref().ok_or("set up mapped pricing first")?;
            if c.currency != terms.currency {
                return Err("check member currency against the shared terms".into());
            }
            if let Some(r) = p.renewal.take() {
                writeln!(
                    ui.out,
                    "    Replaces renewal {} with {} days' notice.",
                    r.date, r.notice_days
                )?;
            }
            p.agreement = Some(id.to_owned());
            p.validate()?;
            updates.insert(key, encode_settings(p)?);
        }
    }
    if !change_members && existing.is_some() && !updates.is_empty() {
        writeln!(
            ui.out,
            "Finish binding the listed members before changing terms. If detaching, cancel and rerun with --members instead."
        )?;
    } else if !change_members {
        prompt_terms(ui, &mut terms)?;
        show_commitment(ui, &terms)?;
        if ui.confirm(
            "Set or clear a billable seat commitment across subscriptions?",
            false,
        )? {
            for (scope, &key) in &members {
                let contract = profiles[key]
                    .contract
                    .as_ref()
                    .ok_or("missing member pricing")?;
                for (tier, rates) in &contract.tiers {
                    if rates.monthly_cents > 0 && rates.included.is_none() {
                        writeln!(ui.out, "  {scope}/{tier}")?;
                    }
                }
            }
            super::wizard::prompt_commitment(
                ui,
                &mut terms.commitment,
                "net after member discounts",
            )?;
            terms.validate()?;
        }
    }
    for (scope, &key) in &members {
        let contract = profiles[key]
            .contract
            .as_ref()
            .ok_or("missing member pricing")?;
        terms.check_member(scope, contract)?;
    }
    if !split && existing == Some(&terms) && updates.is_empty() {
        writeln!(ui.out, "No settings changed.")?;
        return Ok(());
    }
    if !split {
        show_terms(
            ui,
            terms.minimum_monthly_cents,
            terms.fixed_monthly_cents,
            terms.renewal.as_ref(),
        )?;
        show_commitment(ui, &terms)?;
    }
    for key in departures.keys() {
        writeln!(
            ui.out,
            "  Bill {key} separately, keeping its tier rates, quantities and discount."
        )?;
    }
    for key in updates.keys() {
        writeln!(
            ui.out,
            "  Bind {key} and replace any individual renewal with these shared terms."
        )?;
    }
    let price_changed = change_members
        || existing.is_none_or(|current| {
            current.minimum_monthly_cents != terms.minimum_monthly_cents
                || current.fixed_monthly_cents != terms.fixed_monthly_cents
                || current.commitment != terms.commitment
        });
    // Both scenarios must cover the same subscriptions, including those
    // billed separately on either side of a regrouping.
    let affected = || members.values().chain(departures.keys()).copied();
    let checked_settings = || -> Result<Agreements> {
        let saved = Agreements::read_in(root)?;
        if files != originals(root)?
            || book.terms != saved.terms
            || (original.is_some()
                && (!path.symlink_metadata()?.is_file() || Some(read_settings(&path)?) != original))
        {
            return Err("profiles or agreements changed during editing; start again".into());
        }
        Ok(saved)
    };
    let preview = |ui: Option<&mut Terminal<'_>>| {
        let current = affected()
            .map(|key| Ok((key, parse_profile(key, &files[key])?)))
            .collect::<Result<Vec<_>>>()?;
        super::portfolio::compare_pricing(
            ui,
            checked_settings()?,
            current.iter().map(|(key, p)| (*key, p, &profiles[key])),
            (!split).then_some(&terms),
        )
    };
    let reviewed = if !interrupted
        && price_changed
        && affected().all(|key| profiles[key].inventory_source().is_some())
        && ui.confirm(
            "Preview costs for all affected subscriptions, including separate invoices?",
            false,
        )? {
        Some(preview(Some(ui))?)
    } else {
        None
    };
    writeln!(
        ui.out,
        "Backups retain original comments and formatting. Re-audit all members after saving."
    )?;
    let confirm = if change_members {
        "Save the new invoice grouping and renewal settings?"
    } else {
        "Save this agreement for every listed subscription?"
    };
    if !ui.confirm(confirm, false)? {
        return Ok(());
    }
    if let Some(inputs) = reviewed {
        if preview(None)? != inputs {
            return Err("invoice settings or evidence changed; preview pricing again".into());
        }
    }
    checked_settings()?;
    let updated = (!split).then(|| encode_settings(&terms)).transpose()?;
    for (key, text) in departures {
        let member = root.join(format!("{key}.toml"));
        if let Some(text) = text {
            let backup = backup_and_save(&member, &files[key], Some(&text)).map_err(|error| {
                format!("cannot detach {key}: {error}. Check files and rerun `seatwise contracts agreement {id} --members`")
            })?;
            writeln!(ui.out, "Original {key} profile: {}", backup.display())?;
        }
    }
    if let Some(original) = original {
        if split || existing != Some(&terms) {
            let backup = backup_and_save(&path, &original, updated.as_deref()).map_err(|error| {
                format!("cannot update agreement {id}: {error}. Check files and backups before retrying")
            })?;
            writeln!(ui.out, "Original agreement: {}", backup.display())?;
        }
    } else {
        let updated = updated.ok_or("cannot split an unsaved agreement")?;
        fs::create_dir_all(&dir)?;
        let staging = path.with_extension("toml.tmp");
        write_private_file(&staging, "staged agreement", |mut file| {
            file.write_all(updated.as_bytes())?;
            file.sync_all()?;
            drop(file);
            fs::hard_link(&staging, &path)?;
            Ok(())
        })?;
        fs::remove_file(&staging)?;
    }
    for (key, updated) in updates {
        let member = root.join(format!("{key}.toml"));
        let backup = backup_and_save(&member, &files[key], Some(&updated)).map_err(|error| {
            format!("agreement saved but binding {key} failed: {error}. Check files and rerun `seatwise contracts agreement {id}` to finish")
        })?;
        writeln!(ui.out, "Original {key} profile: {}", backup.display())?;
    }
    if split {
        writeln!(
            ui.out,
            "Retired agreement {id}. Check the separate invoices with `seatwise contracts list`."
        )?;
    } else {
        writeln!(ui.out, "Saved shared agreement {id}.")?;
    }
    Ok(())
}

pub(super) fn show_commitment(ui: &mut Terminal<'_>, terms: &Agreement) -> Result<()> {
    if let Some(pool) = &terms.commitment {
        writeln!(
            ui.out,
            "  Pooled billable seats ({}): minimum {} | maximum {} | net shortfall {} cents per missing seat/month",
            pool.tiers.join(", "),
            pool.minimum,
            pool.maximum.map_or("uncapped".into(), |n| n.to_string()),
            pool.shortfall_monthly_cents
        )?;
    }
    Ok(())
}

fn show_terms(
    ui: &mut Terminal<'_>,
    floor: u32,
    fee: u32,
    renewal: Option<&Renewal>,
) -> Result<()> {
    writeln!(
        ui.out,
        "Monthly floor {floor} then fixed fee {fee} (currency hundredths)."
    )?;
    if let Some(r) = renewal {
        writeln!(
            ui.out,
            "Renew {}. Give notice by {}.",
            r.date,
            r.deadline()?
        )?;
    } else {
        writeln!(ui.out, "No renewal reminders.")?;
    }
    Ok(())
}

fn standalone(ui: &mut Terminal<'_>, profile: &mut Profile, currency: &str) -> Result<bool> {
    let contract = profile
        .contract
        .as_mut()
        .ok_or("restore the member's pricing before splitting")?;
    if contract.currency != currency {
        return Err("check member currency against the shared terms".into());
    }
    if profile.agreement.take().is_some() {
        contract.minimum_monthly_cents = number(
            ui,
            "Standalone monthly minimum in hundredths",
            None,
            0..=u32::MAX,
        )?;
        contract.fixed_monthly_cents = number(
            ui,
            "Standalone fixed monthly fee in hundredths",
            None,
            0..=u32::MAX,
        )?;
        let date =
            ui.prompt("Independent renewal YYYY-MM-DD (- for no reminders, Enter to cancel):")?;
        if date.is_empty() {
            return Ok(false);
        }
        if date != "-" {
            super::parse_date(&date)?;
            profile.renewal = Some(Renewal {
                date,
                notice_days: number(ui, "Notice days", None, 0..=730)? as u16,
            });
        }
    } else {
        writeln!(ui.out, "Already unbound. Retain these standalone settings:")?;
    }
    show_terms(
        ui,
        contract.minimum_monthly_cents,
        contract.fixed_monthly_cents,
        profile.renewal.as_ref(),
    )?;
    profile.validate()?;
    Ok(true)
}

fn new_terms<'a>(
    id: &str,
    keys: &str,
    profiles: &BTreeMap<&'a str, Profile>,
    members: &mut Members<'a>,
) -> Result<Agreement> {
    let mut currency = None;
    let mut renewal = None;
    for key in keys.split(',').map(str::trim) {
        let (&key, p) = profiles
            .get_key_value(key)
            .ok_or("choose a listed profile key")?;
        let c = p.contract.as_ref().ok_or("set up mapped pricing first")?;
        let scope = format!("{}/{}", p.application, p.workspace);
        if members.insert(scope, key).is_some() {
            return Err("choose distinct profile keys".into());
        }
        if currency
            .replace(&c.currency)
            .is_some_and(|old| old != &c.currency)
        {
            return Err("all agreement members must use the same currency".into());
        }
        if let Some(date) = &p.renewal {
            if renewal.replace(date).is_some_and(|old| old != date) {
                return Err(
                    "resolve different renewal terms before combining subscriptions".into(),
                );
            }
        }
    }
    Ok(Agreement {
        id: id.to_owned(),
        currency: currency.ok_or("missing currency")?.clone(),
        members: members.keys().cloned().collect(),
        minimum_monthly_cents: 0,
        fixed_monthly_cents: 0,
        commitment: None,
        renewal: renewal.cloned(),
    })
}

fn prompt_terms(ui: &mut Terminal<'_>, terms: &mut Agreement) -> Result<()> {
    terms.minimum_monthly_cents = number(
        ui,
        "Minimum monthly spend in hundredths",
        Some(terms.minimum_monthly_cents),
        0..=u32::MAX,
    )?;
    terms.fixed_monthly_cents = number(
        ui,
        "Fixed monthly fee in hundredths",
        Some(terms.fixed_monthly_cents),
        0..=u32::MAX,
    )?;
    let current = terms.renewal.as_ref();
    let date = ui.prompt(&format!(
        "Renewal YYYY-MM-DD (Enter to retain {}, - to clear):",
        current.map_or("none", |r| r.date.as_str())
    ))?;
    if date == "-" {
        terms.renewal = None;
    } else if !date.is_empty() || current.is_some() {
        let date = current
            .filter(|_| date.is_empty())
            .map_or(date, |r| r.date.clone());
        super::parse_date(&date)?;
        terms.renewal = Some(Renewal {
            date,
            notice_days: number(
                ui,
                "Notice days",
                current.map(|r| u32::from(r.notice_days)),
                0..=730,
            )? as u16,
        });
    }
    terms.validate()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Workspace(PathBuf);

    impl Workspace {
        fn new(label: &str) -> Self {
            let root = std::env::temp_dir()
                .join(format!("seatwise-billing-{}-{label}", std::process::id()));
            fs::create_dir(&root).unwrap();
            for (key, workspace) in [("first", "east"), ("second", "west")] {
                let text = include_str!("../../../examples/custom.toml")
                    .lines()
                    .filter(|line| !line.starts_with("csv =") && !line.starts_with("as_of ="))
                    .collect::<Vec<_>>()
                    .join("\n")
                    .replace("\"sample\"", &format!("\"{workspace}\""))
                    .replace("fixed_monthly_cents = 1000", "fixed_monthly_cents = 0");
                fs::write(root.join(format!("{key}.toml")), text).unwrap();
            }
            Self(root)
        }

        fn run(&self, answers: &str) -> Result<String> {
            self.edit(answers, false)
        }

        fn members(&self, answers: &str) -> Result<String> {
            self.edit(answers, true)
        }

        fn edit(&self, answers: &str, change_members: bool) -> Result<String> {
            let mut out = Vec::new();
            let mut input = answers.as_bytes();
            let mut ui = Terminal {
                input: Some(&mut input),
                out: &mut out,
                color: false,
            };
            edit(&mut ui, "suite", &self.0, change_members)?;
            Ok(String::from_utf8(out)?)
        }
    }

    impl Drop for Workspace {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn oversized_formatted_member_stops_the_whole_invoice_before_writing() {
        let d = Workspace::new("member-limit");
        let profile = "version=1\napplication='custom'\nworkspace='west'\ninbox=''\n\
                       [policy]\n[contract]\ncurrency='USD'\nmodel='per_assignment'\n\
                       tiers.pro={monthly_cents=1000}";
        // Compact TOML fits exactly; the new binding and formatting do not.
        let full = profile.replace(
            "''",
            &format!("'{}'", "a".repeat(1024 * 1024 - profile.len())),
        );
        fs::write(d.0.join("second.toml"), &full).unwrap();
        let before = originals(&d.0).unwrap();
        let error = d.run("first,second\n15000\n500\n\n\n\ny\n").unwrap_err();
        assert!(error.to_string().contains("1 MiB"), "{error}");
        assert_eq!(originals(&d.0).unwrap(), before);
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 2);
    }

    #[test]
    fn one_invoice_requires_consent_then_only_updates_shared_terms() {
        let d = Workspace::new("edit");
        let before = originals(&d.0).unwrap();
        let log = d.run("first, second\n15000\n500\n\n\n\n\n").unwrap();
        assert!(log.contains("first: custom/east") && log.contains("second: custom/west"));
        assert_eq!(before, originals(&d.0).unwrap());
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 2);
        d.run("second,first\n15000\n500\n\n\n\ny\n").unwrap();
        let bound = originals(&d.0).unwrap();
        let book = Agreements::read_in(&d.0).unwrap();
        let terms = &book.terms["suite"];
        assert_eq!(terms.members, ["custom/east", "custom/west"]);
        assert_eq!(terms.renewal.as_ref().unwrap().notice_days, 60);
        for (key, text) in &bound {
            let p = parse_profile(key, text).unwrap();
            assert!(p.renewal.is_none());
            assert_eq!(book.resolve(&p).unwrap().as_ref(), Some(terms));
            let backup = fs::read_dir(&d.0)
                .unwrap()
                .map(|e| e.unwrap().path())
                .find(|p| {
                    p.extension().is_some_and(|extension| extension == "bak")
                        && p.file_name().unwrap().to_str().unwrap().starts_with(key)
                })
                .unwrap();
            assert_eq!(fs::read_to_string(&backup).unwrap(), before[key]);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    backup.metadata().unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
        }
        d.run("20000\n\n2028-02-01\n30\n\nn\n").unwrap();
        assert_eq!(book.terms, Agreements::read_in(&d.0).unwrap().terms);
        d.run("20000\n\n-\n\ny\n").unwrap();
        let updated = Agreements::read_in(&d.0).unwrap();
        assert_eq!(updated.terms["suite"].minimum_monthly_cents, 20000);
        assert_eq!(updated.terms["suite"].fixed_monthly_cents, 500);
        assert!(updated.terms["suite"].renewal.is_none());
        assert_eq!(bound, originals(&d.0).unwrap());
        assert_eq!(fs::read_dir(d.0.join("agreements")).unwrap().count(), 2);
    }

    #[test]
    fn quantity_terms_require_net_rates_and_cannot_lose_a_member_silently() {
        let d = Workspace::new("quantities");
        let original = originals(&d.0).unwrap();
        let create = |fee: u32, save: &str| {
            d.run(&format!("first,second\n0\n0\n\n\ny\ncustom/east/pro,custom/west/pro\n12\n{fee}\ny\n15\n{save}\n"))
        };
        assert!(
            create(1801, "y")
                .unwrap_err()
                .to_string()
                .contains("discounted marginal rate")
        );
        create(1800, "").unwrap();
        assert_eq!(originals(&d.0).unwrap(), original);
        let output = create(1800, "y").unwrap();
        assert!(output.contains("net shortfall 1800"));
        let saved = Agreements::read_in(&d.0).unwrap();
        assert_eq!(
            saved.terms["suite"].commitment.as_ref().unwrap().minimum,
            12
        );
        fs::write(
            d.0.join("third.toml"),
            original["second"].replace("\"west\"", "\"north\""),
        )
        .unwrap();
        let before = originals(&d.0).unwrap();
        let error = d.members("first,third\n").unwrap_err();
        assert!(error.to_string().contains("edit or clear"));
        assert_eq!(before, originals(&d.0).unwrap());
        d.run("\n\n\n\ny\n-\ny\n").unwrap();
        assert!(
            Agreements::read_in(&d.0).unwrap().terms["suite"]
                .commitment
                .is_none()
        );
        assert_eq!(before, originals(&d.0).unwrap());
    }

    #[test]
    fn incomplete_binding_cannot_be_priced_and_can_be_finished_without_rewriting_members() {
        let d = Workspace::new("recovery");
        let locked = d.0.join("second.toml.tmp");
        fs::write(&locked, "other editor").unwrap();
        let error = d
            .run("first,second\n0\n500\n2029-01-01\n45\n\ny\n")
            .unwrap_err();
        assert!(error.to_string().contains("binding second failed"));
        let intermediate = originals(&d.0).unwrap();
        let book = Agreements::read_in(&d.0).unwrap();
        let second = parse_profile("second", &intermediate["second"]).unwrap();
        assert!(book.resolve(&second).is_err());
        assert_eq!(fs::read_to_string(&locked).unwrap(), "other editor");
        fs::remove_file(locked).unwrap();
        d.run("\n").unwrap();
        assert_eq!(intermediate, originals(&d.0).unwrap());
        d.run("y\n").unwrap();
        let complete = originals(&d.0).unwrap();
        assert_eq!(complete["first"], intermediate["first"]);
        assert_eq!(book.terms, Agreements::read_in(&d.0).unwrap().terms);
        for (key, text) in complete {
            assert!(
                book.resolve(&parse_profile(&key, &text).unwrap())
                    .unwrap()
                    .is_some()
            );
        }
    }

    #[test]
    fn incompatible_or_incomplete_members_never_create_an_agreement() {
        let d = Workspace::new("invalid");
        let file = d.0.join("second.toml");
        let original = fs::read_to_string(&file).unwrap();
        for keys in ["first,first", "first", "first,other"] {
            assert!(d.run(&format!("{keys}\n0\n500\n\n\ny\n")).is_err());
        }
        for invalid in [
            original.replace("USD", "EUR"),
            original.replace("2028-01-01", "2028-02-01"),
            original.replace("fixed_monthly_cents = 0", "fixed_monthly_cents = 500"),
        ] {
            fs::write(&file, &invalid).unwrap();
            assert!(d.run("first,second\n0\n500\n\n\ny\n").is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), invalid);
        }
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 2);
    }

    #[test]
    fn replacing_members_preserves_the_shared_terms_and_requires_individual_billing() {
        let d = Workspace::new("replace");
        assert!(d.members("-\n").is_err());
        let third = originals(&d.0).unwrap()["first"].replace("\"east\"", "\"north\"");
        let path = d.0.join("third.toml");
        fs::write(&path, &third).unwrap();
        d.run("first,second\n15000\n500\n\n\n\ny\n").unwrap();
        let before = originals(&d.0).unwrap();
        let book = Agreements::read_in(&d.0).unwrap();
        for keys in ["first", "first,first", "first,missing"] {
            assert!(d.members(&format!("{keys}\n")).is_err());
        }
        for invalid in [
            third.replace("USD", "EUR"),
            third.replace("2028-01-01", "2028-02-01"),
            third.replace("fixed_monthly_cents = 0", "fixed_monthly_cents = 20"),
        ] {
            fs::write(&path, invalid).unwrap();
            let error = d.members("first,third\n").unwrap_err();
            assert!(error.to_string().contains("listed profile key"));
        }
        fs::write(&path, third).unwrap();
        d.members("first,third\n5000\n230\n\n").unwrap();
        d.members("first,third\n5000\n230\n2029-04-01\n30\n\n")
            .unwrap();
        assert_eq!(originals(&d.0).unwrap(), before);
        assert_eq!(Agreements::read_in(&d.0).unwrap().terms, book.terms);
        d.members("first,third\n5000\n230\n2029-04-01\n30\ny\n")
            .unwrap();
        let updated = originals(&d.0).unwrap();
        assert_eq!(updated["first"], before["first"]);
        let mut expected = book.terms["suite"].clone();
        expected.members = vec!["custom/east".into(), "custom/north".into()];
        let after = Agreements::read_in(&d.0).unwrap();
        for key in ["first", "third"] {
            let p = parse_profile(key, &updated[key]).unwrap();
            assert_eq!(after.resolve(&p).unwrap().as_ref(), Some(&expected));
            assert!(p.renewal.is_none());
        }
        let west = parse_profile("second", &updated["second"]).unwrap();
        assert!(after.resolve(&west).unwrap().is_none());
        assert_eq!(
            west.renewal.unwrap().deadline().unwrap().to_string(),
            "2029-03-02"
        );
        let contract = west.contract.unwrap();
        assert_eq!(contract.minimum_monthly_cents, 5000);
        assert_eq!(contract.fixed_monthly_cents, 230);
        assert_eq!(contract.tiers["pro"].purchased, Some(5));
        assert_eq!(contract.discount_bps, 1000);
    }

    #[test]
    fn interrupted_split_blocks_pricing_and_resumes_without_rewriting_detached_profiles() {
        let d = Workspace::new("split");
        for (key, text) in originals(&d.0).unwrap() {
            fs::write(
                d.0.join(format!("{key}.toml")),
                format!("csv='{key}.csv'\nas_of='2026-12-20'\n{text}"),
            )
            .unwrap();
        }
        d.run("first,second\n15000\n500\n\n\n\nn\ny\n").unwrap();
        let shared = d.0.join("agreements/suite.toml");
        let original = fs::read_to_string(&shared).unwrap();
        let locked = d.0.join("second.toml.tmp");
        fs::write(&locked, "other editor").unwrap();
        let answers = "-\n0\n200\n2029-02-01\n20\n7500\n0\n-\nn\ny\n";
        assert!(
            d.members(answers)
                .unwrap_err()
                .to_string()
                .contains("cannot detach second")
        );
        let partial = originals(&d.0).unwrap();
        let first = parse_profile("first", &partial["first"]).unwrap();
        let book = Agreements::read_in(&d.0).unwrap();
        assert!(book.resolve(&first).is_err());
        assert_eq!(fs::read_to_string(&shared).unwrap(), original);
        assert_eq!(fs::read_to_string(&locked).unwrap(), "other editor");
        fs::remove_file(locked).unwrap();

        let resumed = d.members("-\n7500\n0\n-\ny\n").unwrap();
        assert!(resumed.contains("Already unbound") && resumed.contains("Retired agreement"));
        assert!(!resumed.contains("Preview costs"));
        assert!(!shared.exists());
        let book = Agreements::read_in(&d.0).unwrap();
        let files = originals(&d.0).unwrap();
        assert_eq!(files["first"], partial["first"]);
        assert!(book.resolve(&first).unwrap().is_none());
        assert_eq!(first.renewal.unwrap().date, "2029-02-01");
        let second = parse_profile("second", &files["second"]).unwrap();
        assert!(book.resolve(&second).unwrap().is_none());
        assert!(second.renewal.is_none());
        assert_eq!(second.contract.unwrap().minimum_monthly_cents, 7500);
        let backups = fs::read_dir(d.0.join("agreements"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect::<Vec<_>>();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read_to_string(&backups[0]).unwrap(), original);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                backups[0].metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn interrupted_addition_requires_binding_before_further_membership_changes() {
        let d = Workspace::new("add");
        let third = originals(&d.0).unwrap()["first"].replace("\"east\"", "\"north\"");
        fs::write(d.0.join("third.toml"), third).unwrap();
        d.run("first,second\n0\n500\n\n\n\ny\n").unwrap();
        let locked = d.0.join("third.toml.tmp");
        fs::write(&locked, "other editor").unwrap();
        let error = d.members("first,second,third\ny\n").unwrap_err();
        assert!(error.to_string().contains("binding third failed"));
        let book = Agreements::read_in(&d.0).unwrap();
        let third = || parse_profile("third", &originals(&d.0).unwrap()["third"]).unwrap();
        assert!(book.resolve(&third()).is_err());
        fs::remove_file(locked).unwrap();
        let error = d.members("first,third\n").unwrap_err();
        assert!(error.to_string().contains("finish binding third"));
        d.run("y\n").unwrap();
        assert_eq!(book.resolve(&third()).unwrap().unwrap().members.len(), 3);
    }
}
