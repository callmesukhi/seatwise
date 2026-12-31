//! Offline application and task selection for interactive sessions.

use super::{CATALOG, Profile, Result, Terminal, matches_query};
use crate::apps::{Application, Collection, find};

const START: &[(&str, &str)] = &[
    ("1", "Connect an application"),
    ("0", "Browse applications and compare plans"),
];
const COMMON: &[(&str, &str)] = &[
    ("13", "Prepare, import or fetch activity evidence"),
    ("2", "Audit one profile"),
    ("3", "Audit all applications"),
    ("4", "Review recommendations"),
    ("23", "Investigate manual reviews without emails"),
    ("5", "View contract terms"),
    ("6", "Review renewal deadlines"),
    ("7", "Export executive report"),
    ("10", "Edit subscription settings"),
];
const EVIDENCE: &[(&str, &str)] = &[
    ("9", "Check profile settings"),
    ("29", "Deliver a completed inventory to a saved inbox"),
    ("28", "Check all scheduled audit inputs"),
    ("20", "Compare inventory and assignment owners"),
    ("21", "Prepare assignment evidence templates"),
    ("30", "Analyze JetBrains License Vault usage"),
];
const REVIEW: &[(&str, &str)] = &[
    ("14", "Review proposals across profiles"),
    ("24", "Prepare or check external review decisions"),
    ("26", "Prepare one team's sheet or combine team responses"),
    ("25", "Record pending decisions in a private copy"),
    ("27", "Save or verify a pre-change assignment snapshot"),
    ("22", "Compare a middleware dry run"),
    ("15", "Prepare blank verification templates"),
    ("11", "Verify a manual worklist"),
];
const FINANCE: &[(&str, &str)] = &[
    ("8", "Compare audit history"),
    ("12", "Estimate peak-seat overages"),
    ("16", "Reconcile paid invoices"),
    ("17", "Create or edit a shared agreement"),
    ("18", "Change agreement members or split an invoice"),
    ("19", "Save a billing scope for past invoices"),
];

fn tasks(ui: &mut Terminal<'_>, items: &[(&str, &str)]) -> Result<()> {
    for (key, label) in items {
        writeln!(ui.out, " {key:>2}  {label}")?;
    }
    Ok(())
}

pub(super) fn home_choice(ui: &mut Terminal<'_>, entries: &[(String, Profile)]) -> Result<String> {
    ui.step("\nWhat would you like to do?")?;
    tasks(ui, START)?;
    let mut expanded = false;
    if !entries.is_empty() {
        tasks(ui, COMMON)?;
    }
    loop {
        let choice = ui.prompt(if expanded {
            "Number or profile key, Enter to quit:"
        } else if entries.is_empty() {
            "Number, ? for all tasks, + to add, Enter to quit:"
        } else {
            "Number or profile key, ? for all tasks, + to add, Enter to quit:"
        })?;
        match choice.as_str() {
            "?" if !expanded => {
                if entries.is_empty() {
                    tasks(ui, COMMON)?;
                }
                ui.step("\nEvidence and settings")?;
                tasks(ui, EVIDENCE)?;
                ui.step("Review and verification")?;
                tasks(ui, REVIEW)?;
                ui.step("Contracts and history")?;
                tasks(ui, FINANCE)?;
                expanded = true;
            }
            "?" => writeln!(ui.out, "All tasks are listed above.")?,
            "" | "+" => return Ok(choice),
            _ if [START, COMMON, EVIDENCE, REVIEW, FINANCE]
                .into_iter()
                .flatten()
                .any(|(key, _)| *key == choice)
                || entries.iter().any(|(key, _)| *key == choice) =>
            {
                return Ok(choice);
            }
            _ => writeln!(ui.out, "Choose a task number or a saved profile key.")?,
        }
    }
}

fn source_label(app: &Application) -> &'static str {
    match app.collection {
        Collection::People => "Figma People CSV",
        Collection::Template if app.id == "jetbrains" => "Vault usage / seat template",
        Collection::Template => "Unverified template",
        Collection::Mapped if app.id == "custom" => "Your CSV and rules",
        Collection::Mapped if app.plans().any(|p| p.capabilities.native_format.is_some()) => {
            "CSV / report import"
        }
        Collection::Mapped => "Mapped CSV",
        _ => "CSV / optional API",
    }
}

pub(super) fn application(ui: &mut Terminal<'_>) -> Result<Option<&'static Application>> {
    const PAGE: usize = 8;
    loop {
        let query = ui
            .prompt("Search by name, key or category (Enter for all):")?
            .to_ascii_lowercase();
        let mut matches: Vec<_> = CATALOG
            .iter()
            .filter(|app| matches_query(app, &query))
            .collect();
        matches.sort_by_cached_key(|app| (app.id != query, app.name.to_ascii_lowercase()));
        let mut start = 0;
        loop {
            let end = (start + PAGE).min(matches.len());
            if matches.is_empty() {
                writeln!(
                    ui.out,
                    "No matches. Search again or enter custom to map your own CSV."
                )?;
            } else {
                ui.step(&format!(
                    "Applications {}-{} of {} | Sources depend on the plan",
                    start + 1,
                    end,
                    matches.len()
                ))?;
                for (i, app) in matches[start..end].iter().enumerate() {
                    writeln!(
                        ui.out,
                        "{:>3}  {:26} {:24} {}",
                        start + i + 1,
                        app.name,
                        app.id,
                        source_label(app)
                    )?;
                }
            }
            if end < matches.len() || start > 0 {
                let navigation = match (end < matches.len(), start > 0) {
                    (true, true) => "[n] Next  [p] Previous",
                    (true, false) => "[n] Next",
                    _ => "[p] Previous",
                };
                writeln!(ui.out, "  {navigation}")?;
            }

            let input = ui
                .prompt("Number or key, / to search again, Enter to cancel:")?
                .to_ascii_lowercase();
            match input.as_str() {
                "" => return Ok(None),
                "/" => break,
                "n" if end < matches.len() => start = end,
                "p" if start > 0 => start -= PAGE,
                "custom" if matches.is_empty() => return Ok(find("custom")),
                _ => {
                    if let Some(app) = matches.iter().find(|app| app.id == input) {
                        return Ok(Some(app));
                    }
                    if let Ok(n) = input.parse::<usize>() {
                        if n > start && n <= end {
                            return Ok(Some(matches[n - 1]));
                        }
                    }
                    writeln!(
                        ui.out,
                        "Choose a displayed number or a matching application key."
                    )?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pick(answers: &str) -> (Option<&'static str>, String) {
        let mut screen = Vec::new();
        let app = application(&mut Terminal {
            input: Some(&mut answers.as_bytes()),
            out: &mut screen,
            color: false,
        })
        .unwrap();
        (app.map(|a| a.id), String::from_utf8(screen).unwrap())
    }

    #[test]
    fn picker_retries_off_page_numbers_and_resets_the_selection_after_search() {
        let (id, screen) = pick("\nn\n1\np\n/\nZoOm\n2\n");
        assert_eq!(id, Some("zoominfo"));
        assert!(screen.contains("Applications 9-16"));
        assert!(screen.contains("Choose a displayed number"));
        assert!(screen.contains("Applications 1-2 of 2"));
        assert!(screen.contains("CSV / optional API"));
        assert_eq!(pick("Communication\nsLaCk\n").0, Some("slack"));
    }

    #[test]
    fn empty_search_and_templates_do_not_implicitly_select_a_product() {
        let (id, screen) = pick("absent application\n1\n/\nCanva\n\n");
        assert_eq!(id, None);
        assert!(screen.contains("No matches") && screen.contains("Unverified template"));
        assert_eq!(pick("absent application\ncustom\n").0, Some("custom"));
    }

    #[test]
    fn first_run_is_compact_but_keeps_advanced_shortcuts() {
        let mut out = Vec::new();
        let mut input = &b"21\nmissing\n?\n22\n"[..];
        let mut ui = Terminal {
            input: Some(&mut input),
            out: &mut out,
            color: false,
        };
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), "21");
        assert_eq!(home_choice(&mut ui, &[]).unwrap(), "22");
        let screen = String::from_utf8(out).unwrap();
        let (initial, expanded) = screen.split_once("Choose a task number").unwrap();
        assert!(
            initial.contains("Connect an application") && !initial.contains("Audit one profile")
        );
        assert!(
            expanded.contains("Compare a middleware dry run")
                && expanded.contains("Audit one profile")
        );
    }
}
