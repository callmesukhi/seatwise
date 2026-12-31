//! A host supplies the complete snapshot. No CLI features or external parsers.

#![forbid(unsafe_code)]

use seatwise::apps::{contracts::invoices, portfolio::Workspace};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let design = b"version=1\napplication='figma'\nworkspace='design'\n\
        config='seatwise.toml'\ninbox='exports'\n";
    let workspace = Workspace::from_files([
        ("seatwise.d/design.toml", design.as_slice()),
        ("seatwise.toml", include_bytes!("seatwise.toml")),
        (
            "exports/people-2026-12-20.csv",
            include_bytes!("people.sample.csv"),
        ),
        ("seatwise.d/training.toml", include_bytes!("custom.toml")),
        (
            "examples/licenses.sample.csv",
            include_bytes!("licenses.sample.csv"),
        ),
    ])?;
    let today = "2026-12-20".parse()?;
    let report = workspace.audit(today)?;
    assert_eq!((report.totals.audited, report.totals.changes), (17, 5));
    let preview = workspace.preview(today, &[("training", &[3]), ("design", &[6])])?;
    assert_eq!(
        (preview.totals.changes, preview.totals.without_estimate),
        (2, 1)
    );
    let usd = &preview.totals.currencies["USD"];
    assert_eq!(usd.current_monthly_cents, 10900);
    assert_eq!(usd.renewal_annual_savings_cents, 43200);

    let dates = workspace.renewals(today, None)?;
    assert_eq!(dates.missing, ["design"]);
    assert_eq!(dates.notices[0].notice_deadline, "2027-11-02");
    let paid = b"application,workspace,month,currency,baseline_cents,paid_cents,confirmed\n\
        custom,sample,2026-11,USD,10900,10900,true\n";
    let invoices = invoices::reconcile(&workspace.billing_scope()?, paid.as_slice(), today, None)?;
    let november = &invoices.months["2026-11"]["USD"];
    let confirmed = november.amounts.as_ref().ok_or("no confirmed invoices")?;
    assert_eq!(confirmed.realized_savings_cents, 0);
    println!(
        "{} proposals, {} selected, {} unpriced subscription. Confirmed November savings: {} USD cents.",
        report.totals.changes,
        preview.totals.changes,
        preview.totals.without_estimate,
        confirmed.realized_savings_cents
    );
    Ok(())
}
