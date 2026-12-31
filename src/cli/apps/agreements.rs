//! Guided local billing setup. Publish the reverse membership index first so
//! interrupted profile updates cannot silently produce standalone invoices.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

use super::{
    Agreement, Agreements, Profile, ROOT, Result, Terminal, parse_profile, portfolio::Coverage,
    profile_keys, setup::number, wizard::replace, write_private_file,
};
use crate::apps::{contracts::Renewal, valid_key};

pub(in crate::cli) fn manage(ui: &mut Terminal<'_>, id: &str) -> Result<()> {
    if ui.input.is_none() {
        return Err("managing a shared agreement requires an interactive terminal".into());
    }
    edit(ui, id, Path::new(ROOT))
}

fn originals(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut files = BTreeMap::new();
    for key in profile_keys(root)? {
        let path = root.join(format!("{key}.toml"));
        if !path.symlink_metadata()?.is_file() {
            return Err("manage agreements only with regular profile files".into());
        }
        files.insert(key, fs::read_to_string(path)?);
    }
    Ok(files)
}

fn edit(ui: &mut Terminal<'_>, id: &str, root: &Path) -> Result<()> {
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
    let original = if existing.is_some() {
        if !path.symlink_metadata()?.is_file() {
            return Err("edit only a regular agreement file".into());
        }
        Some(fs::read_to_string(&path)?)
    } else {
        None
    };
    let files = originals(root)?;
    let mut coverage = Coverage::default();
    let mut profiles = BTreeMap::new();
    let mut members = BTreeMap::new();
    for (key, text) in &files {
        let p = parse_profile(key, text)?;
        coverage.check_subscription(&p, p.account.as_deref())?;
        let scope = format!("{}/{}", p.application, p.workspace);
        let declared = book.members.get(&scope).map(String::as_str);
        if declared == Some(id) && p.agreement.is_none() {
            // A previous run may have stopped after saving the agreement.
            writeln!(ui.out, "Missing binding: {key} ({scope})")?;
        } else if declared == Some(id) || p.agreement.as_deref() == Some(id) {
            book.resolve(&p)?;
        }
        if declared == Some(id) {
            members.insert(scope, key.as_str());
        } else if existing.is_none() && declared.is_none() && p.agreement.is_none() {
            if let Some(c) = &p.contract {
                if let Err(reason) = Agreement::check_pricing(c) {
                    writeln!(ui.out, "  {key} unavailable: {reason}")?;
                    continue;
                }
                writeln!(ui.out, "  {key}: {scope} ({})", c.currency)?;
            }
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
        if profiles.values().filter(|p| p.contract.is_some()).count() < 2 {
            return Err("set up at least two eligible, independently priced profiles first".into());
        }
        let keys = ui.prompt("Profile keys on one invoice, comma-separated (Enter to cancel):")?;
        if keys.is_empty() {
            return Ok(());
        }
        new_terms(id, &keys, &profiles, &mut members)?
    };
    terms.validate()?;
    ui.step(&format!(
        "Agreement {id} / {} / one invoice",
        terms.currency
    ))?;
    let mut updates = BTreeMap::new();
    for (scope, key) in members {
        let mut p = profiles.remove(key).ok_or("missing member profile")?;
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
            updates.insert(key, toml::to_string_pretty(&p)?);
        }
    }
    if existing.is_some() && !updates.is_empty() {
        writeln!(
            ui.out,
            "Finish binding the listed members before changing terms."
        )?;
    } else {
        prompt_terms(ui, &mut terms)?;
    }
    if existing == Some(&terms) && updates.is_empty() {
        writeln!(ui.out, "No settings changed.")?;
        return Ok(());
    }
    writeln!(
        ui.out,
        "Monthly floor {} then fixed fee {} ({} hundredths).",
        terms.minimum_monthly_cents, terms.fixed_monthly_cents, terms.currency
    )?;
    if let Some(renewal) = &terms.renewal {
        writeln!(
            ui.out,
            "Renew {}. Give notice by {}.",
            renewal.date,
            renewal.deadline()?
        )?;
    } else {
        writeln!(ui.out, "No renewal reminders.")?;
    }
    for key in updates.keys() {
        writeln!(
            ui.out,
            "  Bind {key} and replace any individual renewal with these shared terms."
        )?;
    }
    writeln!(
        ui.out,
        "Backups retain original comments and formatting. Re-audit all members after saving."
    )?;
    if !ui.confirm("Save this agreement for every listed subscription?", false)? {
        return Ok(());
    }
    if files != originals(root)? || book.terms != Agreements::read_in(root)?.terms {
        return Err("profiles or agreements changed during editing; start again".into());
    }
    let updated = toml::to_string_pretty(&terms)?;
    if let Some(original) = original {
        if existing != Some(&terms) {
            let backup = replace(&path, &original, &updated)?;
            writeln!(ui.out, "Original agreement: {}", backup.display())?;
        }
    } else {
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
        let backup = replace(&member, &files[key], &updated).map_err(|error| {
            format!("agreement saved but binding {key} failed: {error}. Check files and rerun `seatwise contracts agreement {id}` to finish")
        })?;
        writeln!(ui.out, "Original {key} profile: {}", backup.display())?;
    }
    writeln!(ui.out, "Saved shared agreement {id}.")?;
    Ok(())
}

fn new_terms<'a>(
    id: &str,
    keys: &str,
    profiles: &BTreeMap<&'a str, Profile>,
    members: &mut BTreeMap<String, &'a str>,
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
            return Err("choose distinct profiles without an existing agreement".into());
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
                    .replace("\"sample\"", &format!("\"{workspace}\""))
                    .replace("fixed_monthly_cents = 1000", "fixed_monthly_cents = 0");
                fs::write(root.join(format!("{key}.toml")), text).unwrap();
            }
            Self(root)
        }

        fn run(&self, answers: &str) -> Result<String> {
            let mut out = Vec::new();
            let mut input = answers.as_bytes();
            let mut ui = Terminal {
                input: Some(&mut input),
                out: &mut out,
                color: false,
            };
            edit(&mut ui, "suite", &self.0)?;
            Ok(String::from_utf8(out)?)
        }
    }

    impl Drop for Workspace {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn one_invoice_requires_consent_then_only_updates_shared_terms() {
        let d = Workspace::new("edit");
        let before = originals(&d.0).unwrap();
        let log = d.run("first, second\n15000\n500\n\n\n\n").unwrap();
        assert!(log.contains("first: custom/east") && log.contains("second: custom/west"));
        assert_eq!(before, originals(&d.0).unwrap());
        assert_eq!(fs::read_dir(&d.0).unwrap().count(), 2);
        d.run("second,first\n15000\n500\n\n\ny\n").unwrap();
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
        d.run("20000\n\n2028-02-01\n30\nn\n").unwrap();
        assert_eq!(book.terms, Agreements::read_in(&d.0).unwrap().terms);
        d.run("20000\n\n-\ny\n").unwrap();
        let updated = Agreements::read_in(&d.0).unwrap();
        assert_eq!(updated.terms["suite"].minimum_monthly_cents, 20000);
        assert_eq!(updated.terms["suite"].fixed_monthly_cents, 500);
        assert!(updated.terms["suite"].renewal.is_none());
        assert_eq!(bound, originals(&d.0).unwrap());
        assert_eq!(fs::read_dir(d.0.join("agreements")).unwrap().count(), 2);
    }

    #[test]
    fn incomplete_binding_cannot_be_priced_and_can_be_finished_without_rewriting_members() {
        let d = Workspace::new("recovery");
        let locked = d.0.join("second.toml.tmp");
        fs::write(&locked, "other editor").unwrap();
        let error = d
            .run("first,second\n0\n500\n2029-01-01\n45\ny\n")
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
}
