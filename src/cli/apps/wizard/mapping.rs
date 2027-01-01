//! Pick existing CSV headers without guessing column meanings from people's data.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use jiff::civil::Date;

use super::{Action, Policy, Profile, Result, Rule, Terminal};
use crate::apps::evidence::{RESERVED_HEADERS, header_index, inventory_reader};
use crate::cli::{apps, managed::read_artifact};

pub(super) struct Inventory {
    bytes: Vec<u8>,
    date: Date,
    tier_columns: BTreeMap<usize, String>,
    shown_counts: BTreeMap<String, usize>,
}

pub(super) fn choose(
    ui: &mut Terminal<'_>,
    profile: &mut Profile,
    policy: &mut Policy,
) -> Result<Option<Inventory>> {
    ui.step("Use a complete inventory, not an activity log. The first row will be displayed as headers. Enter cancels.")?;
    let path = ui.prompt("Private assignment CSV path:")?;
    if path.is_empty() {
        return Ok(None);
    }
    let bytes = read_artifact(Path::new(&path), "assignment CSV", 64)?;
    let stamp = ui.prompt("UTC export date YYYY-MM-DD:")?;
    if stamp.is_empty() {
        return Ok(None);
    }
    let date = apps::parse_date(&stamp)?;
    if date > crate::people::today() {
        return Err("inventory cannot be from the future".into());
    }
    let Some(tier_columns) = pick(ui, &bytes, policy)? else {
        return Ok(None);
    };
    profile.csv = Some(path.into());
    profile.as_of = Some(stamp);
    Ok(Some(Inventory {
        bytes,
        date,
        tier_columns,
        shown_counts: BTreeMap::new(),
    }))
}

fn pick(
    ui: &mut Terminal<'_>,
    bytes: &[u8],
    policy: &mut Policy,
) -> Result<Option<BTreeMap<usize, String>>> {
    let mut csv = inventory_reader(bytes);
    let headers = csv.headers().map_err(|_| "cannot read CSV headers")?;
    if headers.len() > 256
        || headers
            .iter()
            .any(|h| h.len() > 128 || h.contains('@') || h.chars().any(char::is_control))
    {
        return Err(
            "use up to 256 short headers (128 bytes each) without emails or control characters"
                .into(),
        );
    }
    header_index(headers)?;
    let mut available = BTreeMap::new();
    for (i, h) in headers.iter().enumerate() {
        if !RESERVED_HEADERS.contains(&h) {
            available.insert(i + 1, h.to_owned());
        }
    }
    if available.len() < 5 {
        return Err(
            "need separate email, license, protection, assignment and activity columns".into(),
        );
    }
    writeln!(ui.out, "CSV columns (reserved fields omitted):")?;
    for (number, name) in &available {
        writeln!(ui.out, "  {number:>3}  {}", name.escape_debug())?;
    }
    for (label, column) in [
        ("Email", &mut policy.email),
        ("License key", &mut policy.license),
        ("Protection flag (true/false)", &mut policy.protected),
        ("Assignment date (YYYY-MM-DD)", &mut policy.assigned),
    ] {
        loop {
            let answer = ui.prompt(&format!("{label} column number:"))?;
            if answer.is_empty() {
                return Ok(None);
            }
            if let Some(name) = answer
                .parse::<usize>()
                .ok()
                .and_then(|n| available.remove(&n))
            {
                *column = name;
                break;
            }
            writeln!(ui.out, "Choose an unused number from the list.")?;
        }
    }
    let signals = dates(
        ui,
        &available,
        "Meaningful last-use dates (one or more column numbers, comma separated):",
    )?;
    if signals.is_empty() {
        return Ok(None);
    }
    available.retain(|_, h| !signals.contains(h));
    policy.signals = signals;
    writeln!(
        ui.out,
        "Email: {} | license: {} | protected: {} | assigned: {} | activity: {:?}",
        policy.email.escape_debug(),
        policy.license.escape_debug(),
        policy.protected.escape_debug(),
        policy.assigned.escape_debug(),
        policy.signals
    )?;
    Ok(ui
        .confirm(
            "Use these columns? Values must already be normalized.",
            false,
        )?
        .then_some(available))
}

fn dates(
    ui: &mut Terminal<'_>,
    available: &BTreeMap<usize, String>,
    prompt: &str,
) -> Result<Vec<String>> {
    loop {
        let answer = ui.prompt(prompt)?;
        if answer.is_empty() {
            return Ok(Vec::new());
        }
        let mut used = BTreeSet::new();
        let names = answer
            .split(',')
            .map(|field| {
                let n = field.trim().parse::<usize>().ok()?;
                let name = available.get(&n)?;
                used.insert(n).then(|| name.clone())
            })
            .collect::<Option<Vec<_>>>();
        if let Some(names) = names {
            return Ok(names);
        }
        writeln!(ui.out, "Choose distinct unused column numbers.")?;
    }
}

impl Inventory {
    pub(super) fn tier_activity(
        &self,
        ui: &mut Terminal<'_>,
        key: &str,
        rule: &mut Rule,
    ) -> Result<()> {
        if rule.inactive == Action::Keep || self.tier_columns.is_empty() {
            return Ok(());
        }
        // Separate tiers can rely on the same column, but a single tier must
        // not count one signal as both premium and bundled activity.
        let mut available = self.tier_columns.clone();
        writeln!(ui.out, "Additional date columns for {key}:")?;
        for (n, label) in &available {
            writeln!(ui.out, "  {n:>3}  {}", label.escape_debug())?;
        }
        if matches!(rule.inactive, Action::Downgrade | Action::Review) {
            writeln!(
                ui.out,
                "Stale premium use can flag an otherwise active user."
            )?;
            loop {
                let answer = ui.prompt(
                    "Last premium use date (column number or nonnumeric header, Enter to skip):",
                )?;
                if answer.is_empty() {
                    break;
                }
                let position = answer.parse::<usize>().ok().or_else(|| {
                    available
                        .iter()
                        .find_map(|(&i, h)| (*h == answer).then_some(i))
                });
                if let Some(column) = position.and_then(|i| available.remove(&i)) {
                    rule.premium_activity = Some(column);
                    break;
                }
                writeln!(ui.out, "Choose one unused column from the list.")?;
            }
        }
        if !available.is_empty() {
            writeln!(
                ui.out,
                "Recent use of any service lost with this tier protects the license. Missing dates require review."
            )?;
            rule.bundled_activity = dates(
                ui,
                &available,
                "Bundled service dates (unused column numbers, comma separated, Enter to skip):",
            )?;
        }
        writeln!(
            ui.out,
            "{key} | premium: {} | bundled: {:?}",
            rule.premium_activity
                .as_deref()
                .unwrap_or("(none)")
                .escape_debug(),
            rule.bundled_activity
        )?;
        Ok(())
    }

    pub(super) fn show_tiers(
        &mut self,
        ui: &mut Terminal<'_>,
        profile: &Profile,
        policy: &Policy,
    ) -> Result<()> {
        if !ui.confirm(
            "Show the license keys and assignment counts from the selected column?",
            false,
        )? {
            return Ok(());
        }
        let rows = profile
            .scope()
            .evaluate(self.bytes.as_slice(), policy, self.date, None)?;
        let tiers = &mut self.shown_counts;
        for row in rows {
            *tiers.entry(row.license).or_default() += 1;
        }
        writeln!(
            ui.out,
            "Inventory: {} license keys. No rules inferred. Assigned counts are not purchased quantities.",
            tiers.len()
        )?;
        for (tier, count) in tiers.iter().take(25) {
            writeln!(ui.out, "  {tier}: {count}")?;
        }
        if tiers.len() > 25 {
            writeln!(ui.out, "Showing the first 25 keys only.")?;
        }
        Ok(())
    }

    pub(super) fn preview(&self, ui: &mut Terminal<'_>, profile: &Profile) -> Result<bool> {
        profile.validate()?;
        profile.check_mapped_headers(&self.bytes)?;
        let evaluation = apps::evaluate_bytes(
            profile,
            &self.bytes,
            self.date,
            &mut apps::portfolio::Coverage::default(),
        )?;
        let summary = apps::summarize(profile, self.date, &evaluation)?;
        ui.step("Preview only. No licenses changed or files saved.")?;
        let policy = profile.policy.as_ref().ok_or("missing mapped policy")?;
        writeln!(
            ui.out,
            "Inactivity: {} days by default | assignment grace: {} days | verified coverage: {}",
            policy.days,
            policy.grace_days,
            policy
                .coverage_days
                .map_or("unknown".to_owned(), |d| format!("{d} days"))
        )?;
        for (column, days) in &policy.signal_days {
            writeln!(ui.out, "  {column:?}: {days} days")?;
        }
        if policy
            .coverage_days
            .is_some_and(|d| d < policy.required_days())
        {
            writeln!(
                ui.out,
                "Coverage is shorter than some activity windows. Affected proposals require review."
            )?;
        }
        apps::display_mapped_summary(ui, &summary, &evaluation)?;
        if let Some(contract) = &profile.contract {
            for (key, assigned) in self.shown_counts.iter().take(25) {
                if let Some(tier) = contract.tiers.get(key) {
                    if let Some(purchased) = tier.purchased {
                        writeln!(
                            ui.out,
                            "  {key}: {assigned} assigned | {purchased} purchased | minimum {}",
                            tier.minimum
                        )?;
                    }
                } else {
                    writeln!(ui.out, "  {key}: {assigned} assigned | no contract tier")?;
                }
            }
        }
        let mut gaps = BTreeMap::<_, usize>::new();
        for observation in evaluation.rows.iter().flat_map(|r| r.unresolved_activity()) {
            *gaps.entry(&observation.column).or_default() += 1;
        }
        for (column, count) in gaps {
            writeln!(ui.out, "  Unknown activity in {column:?}: {count}")?;
        }
        if !ui.confirm("Keep this setup and the dated CSV path?", false)? {
            return Ok(false);
        }
        let path = profile.csv.as_deref().ok_or("missing assignment CSV")?;
        if read_artifact(path, "assignment CSV", 64)? != self.bytes {
            return Err("assignment CSV changed during setup; review the new inventory".into());
        }
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn select(csv: &[u8], answers: &str) -> (Result<bool>, Policy, String) {
        let mut policy = Policy::default();
        let mut screen = Vec::new();
        let status = pick(
            &mut Terminal {
                input: Some(&mut answers.as_bytes()),
                out: &mut screen,
                color: false,
            },
            csv,
            &mut policy,
        );
        (
            status.map(|columns| columns.is_some()),
            policy,
            String::from_utf8(screen).unwrap(),
        )
    }

    #[test]
    fn numbers_refer_to_original_positions_and_preserve_quoted_names() {
        let csv = b"user_id, Plan ,\"Last, sale\",Principal,Excluded,Licensed since,Last login\r\n\
                    id1,pro,2025-01-10,lee@example.com,false,2025-01-01,2025-06-01\r\n";
        let (status, policy, text) = select(csv, "1\n4\n4\n2\n5\n6\n3,3\n1\n2\n7, 3\ny\n");
        assert!(status.unwrap());
        assert_eq!(policy.email, "Principal");
        assert_eq!(policy.license, "Plan");
        assert_eq!(policy.protected, "Excluded");
        assert_eq!(policy.assigned, "Licensed since");
        assert_eq!(policy.signals, ["Last login", "Last, sale"]);
        assert!(text.contains("unused number") && text.contains("distinct unused"));
        assert!(!text.contains("user_id") && !text.contains('@') && !text.contains("2025-"));
        assert!(!select(csv, "4\n2\n5\n6\n3\n\n").0.unwrap());
        assert!(!select(csv, "4\n\n").0.unwrap());
    }

    #[test]
    fn reject_ambiguous_or_personal_headers_before_printing_any_field() {
        for invalid in [
            "",
            "a,b,c,d,owner",
            "a,b,c,d,  a  ",
            "a,b,,d,e",
            "lee@example.com,pro,false,2025-01-01,2025-05-01",
            "a,b,c,d,\"e\nf\"",
            "a,b,c,d,e\x1b[31m",
            &"column,".repeat(257),
        ] {
            let (status, _, text) = select(invalid.as_bytes(), "");
            assert!(status.is_err() && text.is_empty());
        }
    }

    #[test]
    fn premium_and_bundled_dates_have_separate_windows_and_effects() {
        let custom = crate::apps::find("custom").unwrap();
        let configure = |window: &str, coverage: u32| {
            let mut screen = Vec::new();
            let mut profile = apps::new_profile(custom, "trial".into(), None);
            let input = format!(
                "team\n\n:csv\nexamples/licenses.sample.csv\n2026-12-20\n\
                 1\n2\n4\n3\n5\ny\n\n\ny\ny\n365\n\n\n\ny\n\
                 pro\ndowngrade\nbasic\n5\n7\n7\n6,6\n6\nbasic\n\n\n\
                 y\n29\n45\n180\n{window}\n{coverage}\n\
                 y\nUSD\nprepaid\n\n\n0\ny\n2000\n6\n2\n\n\n\n\ny\n"
            );
            let kept = super::super::configure(
                &mut Terminal {
                    input: Some(&mut input.as_bytes()),
                    out: &mut screen,
                    color: false,
                },
                custom,
                &mut profile,
            )
            .unwrap();
            assert!(kept);
            (profile, String::from_utf8(screen).unwrap())
        };
        let (profile, screen) = configure("120", 365);
        let saved: Profile = toml::from_str(&toml::to_string(&profile).unwrap()).unwrap();
        let p = saved.policy.unwrap();
        assert_eq!(
            p.licenses["pro"].premium_activity.as_deref(),
            Some("last_premium")
        );
        assert_eq!(p.licenses["pro"].bundled_activity, ["last_use"]);
        assert_eq!(p.window_for("last_login"), 45);
        assert_eq!(p.window_for("last_premium"), 180);
        assert_eq!(p.window_for("last_use"), 120);
        assert!(screen.contains("Reconfirm verified coverage"));
        assert!(screen.contains("\"last_premium\": 180 days"));
        assert!(screen.contains("Choose one unused") && screen.contains("distinct unused"));
        assert!(
            screen.contains("proposals: 1 | reviews: 1 | keeps: 3"),
            "{screen}"
        );
        assert!(screen.contains("Unknown activity in \"last_use\": 1"));
        assert!(screen.contains("pro: 4 assigned | 6 purchased | minimum 2"));
        assert!(screen.contains("current monthly 120.00"));
        assert!(!screen.contains('@'));
        // The same bundled use from April now protects the second assignment too.
        assert!(
            configure("300", 365)
                .1
                .contains("proposals: 0 | reviews: 1 | keeps: 4")
        );
        let (_, short) = configure("120", 179);
        assert!(short.contains("Coverage is shorter"));
        assert!(short.contains("proposals: 0 | reviews: 2 | keeps: 3"));
    }

    #[test]
    fn guided_mapping_runs_a_real_summary_and_requires_final_confirmation() {
        let answers = [
            "team",
            "",
            ":csv",
            "examples/licenses.sample.csv",
            "2026-12-20",
            "1",
            "2",
            "4",
            "3",
            "5,6",
            "y",
            "",
            "",
            "",
            "",
            "y",
            "pro",
            "downgrade",
            "basic",
            "last_premium",
            "basic",
            "",
            "",
            "",
            "",
            "",
        ]
        .join("\n");
        let custom = crate::apps::find("custom").unwrap();
        let template = crate::apps::CATALOG
            .iter()
            .find(|a| a.collection == crate::apps::Collection::Template)
            .unwrap_or(custom);
        for (app, confirm) in [(custom, "y"), (template, "")] {
            let mut screen = Vec::new();
            let mut profile = apps::new_profile(app, "trial".into(), None);
            let input = format!("{answers}\n{confirm}\n");
            let kept = super::super::configure(
                &mut Terminal {
                    input: Some(&mut input.as_bytes()),
                    out: &mut screen,
                    color: false,
                },
                app,
                &mut profile,
            )
            .unwrap();
            assert_eq!(kept, confirm == "y");
            let screen = String::from_utf8(screen).unwrap();
            assert!(screen.contains("pro: 4") && screen.contains("basic: 1"));
            assert!(screen.contains("assignments: 5 | proposals: 2 | reviews: 1 | keeps: 2"));
            assert!(screen.contains("Inactive: 1 | underutilized: 1"));
            assert!(screen.contains("Unknown activity in \"last_use\": 1"));
            assert!(!screen.contains('@') && !screen.contains("2026-12-19"));
            assert_eq!(
                profile.csv.as_deref(),
                Some(Path::new("examples/licenses.sample.csv"))
            );
            assert_eq!(profile.as_of.as_deref(), Some("2026-12-20"));
        }
        let mut profile = apps::new_profile(custom, "trial".into(), None);
        let input = answers.replace("last_premium", "typo\n7") + "\ny\n";
        let mut screen = Vec::new();
        let kept = super::super::configure(
            &mut Terminal {
                input: Some(&mut input.as_bytes()),
                out: &mut screen,
                color: false,
            },
            custom,
            &mut profile,
        )
        .unwrap();
        assert!(
            kept && String::from_utf8(screen)
                .unwrap()
                .contains("Choose one unused")
        );
        assert_eq!(
            profile.policy.unwrap().licenses["pro"]
                .premium_activity
                .as_deref(),
            Some("last_premium")
        );
    }
}
