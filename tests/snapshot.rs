//! Replay a frozen synthetic CLI exchange without CLI features or a workspace.

use std::collections::BTreeMap;

use seatwise::apps::portfolio::decisions::{Decision, DecisionSheet};
use seatwise::apps::verification::{Coverage, Snapshot};

#[test]
fn plan_search_requires_one_edition_and_distinguishes_assignment_checks_from_activity() {
    use seatwise::apps::{PlanFeature, PlanFeature::*, find};

    let keys = |app: &str, features: &[PlanFeature]| {
        find(app)
            .unwrap()
            .matching_plans(features)
            .map(|row| row.plan)
            .collect::<Vec<_>>()
    };
    assert_eq!(keys("claude", &[Reader]), ["enterprise-usage"]);
    assert_eq!(keys("claude", &[Downgrade]), ["team"]);
    assert!(keys("claude", &[Reader, Downgrade]).is_empty());
    assert_eq!(keys("miro", &[Reader, Downgrade]), ["enterprise-flp"]);
    assert!(keys("custom", &[Downgrade]).is_empty());
    assert!(keys("gitlab", &[Downgrade]).is_empty());
    assert_eq!(
        keys("microsoft-365", &[InventoryReader, Report]),
        ["spe-e3", "spe-e5"]
    );
    assert!(keys("microsoft-365", &[ActivityReport]).is_empty());
    assert!(keys("microsoft-365", &[Reader]).is_empty());
    assert_eq!(keys("outreach", &[ActivityReport, Reader]), ["unknown"]);
    assert_eq!(
        keys("figma", &[ActivityReport, Downgrade]),
        ["organization", "enterprise"]
    );
    assert!(keys("figma", &[Reader]).is_empty());
    assert_eq!(
        keys("workday", &[Capacity]),
        ["employee-count", "flex-credits"]
    );
    assert!(keys("workday", &[Report]).is_empty());
}

#[test]
fn notice_pin_stays_fixed_as_deadlines_approach_without_reading_policy_or_inventory() {
    use seatwise::apps::portfolio::Workspace;

    fn saved(profile: &str) -> Workspace<'_> {
        Workspace::from_files([
            ("seatwise.d/training.toml", profile.as_bytes()),
            (
                "seatwise.d/design.toml",
                b"version=1\napplication='figma'\nworkspace='studio'\nconfig='policy.toml'",
            ),
        ])
        .unwrap()
    }
    let training = include_str!("../examples/custom.toml");
    let day = "2027-08-03".parse().unwrap();
    let later = "2027-08-04".parse().unwrap();
    let report = saved(training).renewals_with_pin(day, 90, None).unwrap();
    assert!(report.notices.is_empty());
    assert_eq!(report.missing, ["design"]);
    let pin = report.notice_pin.unwrap();
    assert_eq!(
        pin,
        "087d34b8941fbfe56805486f498c1a19ddb4adec52625db8f9d91b41349744f4"
    );
    let delivered = training
        .replace("2026-12-20", "2027-08-04")
        .replace("2000,", "2100,");
    let due = saved(&delivered)
        .renewals_with_pin(later, 90, Some(&pin))
        .unwrap();
    assert_eq!(due.notices[0].days_remaining, 90);
    assert_eq!(due.notices[0].profile, "training");
    for changed in [
        training.replace("2028-01-01", "2028-02-01"),
        training.replace("notice_days = 60", "notice_days = 30"),
        training.replace("team", "other"),
    ] {
        assert!(
            saved(&changed)
                .renewals_with_pin(day, 90, Some(&pin))
                .is_err()
        );
    }
}

#[test]
fn contract_register_needs_native_settings_but_not_usage_or_assignments() {
    use seatwise::apps::portfolio::{Pricing, Workspace};

    let training = (
        "seatwise.d/training.toml",
        include_bytes!("../examples/custom.toml").as_slice(),
    );
    let design = (
        "seatwise.d/design.toml",
        b"version=1\napplication='figma'\nworkspace='studio'\nconfig='policy.toml'".as_slice(),
    );
    assert!(
        Workspace::from_files([training, design])
            .unwrap()
            .contract_register()
            .is_err()
    );
    let policy = b"figma_plan='organization'\n[billing]\ncurrency='CAD'\nmodel='per_assignment'\nmonthly_price_cents={full=700,dev=500,collab=100}";
    let workspace = Workspace::from_files([training, design, ("policy.toml", policy)]).unwrap();
    let native = workspace.pricing_template("design", false).unwrap();
    assert!(native.contains("[billing]") && native.contains("full = 700"));
    assert!(!native.contains("figma_plan") && !native.contains("purchased"));
    assert!(workspace.pricing_template("training", true).is_err());
    let register = workspace.contract_register().unwrap();
    let Some(Pricing::Figma {
        currency, tiers, ..
    }) = &register.profiles["design"].pricing
    else {
        panic!("expected native billing")
    };
    assert_eq!(currency, "CAD");
    assert_eq!(tiers["Full"].monthly_cents, 700);
    assert!(tiers.values().all(|rate| rate.purchased.is_none()));
    let row = &register.profiles["training"];
    let Some(Pricing::Mapped(terms)) = &row.pricing else {
        panic!("expected mapped billing")
    };
    assert_eq!(terms.tiers["pro"].purchased, Some(5));
    assert_eq!(row.notice_deadline.as_deref(), Some("2027-11-02"));
    assert_eq!(register.with_tier_gaps, 0);
    assert_eq!(
        (
            register.contracts,
            register.without_pricing,
            register.without_renewal
        ),
        (2, 0, 1)
    );
    let missing = include_str!("../examples/custom.toml")
        .split_once("tiers.basic =")
        .unwrap()
        .0;
    let workspace = Workspace::from_files([(training.0, missing.as_bytes())]).unwrap();
    let register = workspace.contract_register().unwrap();
    assert_eq!((register.without_pricing, register.with_tier_gaps), (0, 1));
    assert_eq!(
        register.profiles["training"].unpriced_policy_tiers,
        ["basic"]
    );
}

#[test]
fn peak_offer_replays_closed_quarters_and_rejects_incomparable_terms() {
    use seatwise::apps::portfolio::Workspace;

    let profile = format!(
        "{}\n[contract.true_up]\nstart='2024-01-01'\nfrequency='quarterly'\n\
         tiers.pro={{opening=5,annual_cents=21600}}\n",
        include_str!("../examples/custom.toml")
    );
    let workspace = Workspace::from_files([("seatwise.d/team.toml", profile.as_bytes())]).unwrap();
    let saved = workspace.pricing_template("team", false).unwrap();
    let offered = saved
        .replace("opening = 5", "opening = 6")
        .replace("21600", "24000");
    let peaks = b"application,workspace,currency,start,end_exclusive,license,peak\n\
        custom,sample,USD,2024-07-01,2024-10-01,pro,8\n\
        custom,sample,USD,2024-01-01,2024-04-01,pro,7\n\
        custom,sample,USD,2024-04-01,2024-07-01,pro,6\n";
    let day = "2024-10-01".parse().unwrap();
    let compare = |terms: &str| workspace.compare_peak_pricing(day, "team", terms, peaks);
    let quote = compare(&offered).unwrap();
    assert_eq!(quote.current.estimated_charge_cents, 37800);
    assert_eq!(quote.proposed.estimated_charge_cents, 24000);
    assert_eq!(quote.proposed.periods[2].covered, 7);
    assert_eq!(quote.difference_cents, -13800);
    assert_eq!(compare(&saved).unwrap().difference_cents, 0);
    let ordinary = include_str!("../examples/custom.toml");
    for invalid in [
        offered.replace("2024-01-01", "2024-02-01"),
        offered.replace("quarterly", "annual"),
        offered.replace("USD", "CAD"),
        saved.replace("true_up.tiers.pro", "true_up.tiers.basic"),
        offered.replace("opening = 6", "opening = 11"),
        offered.replace("maximum = 10", "maximum = 7"),
        offered.replace("prepaid", "per_assignment"),
        ordinary[ordinary.find("[contract]").unwrap()..].to_owned(),
        ordinary.to_owned(),
    ] {
        assert!(compare(&invalid).is_err());
    }
    let next = "2025-01-01".parse().unwrap();
    assert!(
        workspace
            .compare_peak_pricing(next, "team", &offered, peaks)
            .is_err()
    );
}

#[test]
fn compare_pricing_uses_the_same_assignments_and_distinguishes_cost_from_opportunity() {
    use seatwise::apps::portfolio::Workspace;

    let day = "2026-12-20".parse().unwrap();
    let saved = include_str!("../examples/custom.toml");
    let start = saved.find("[contract]").unwrap();
    let proposed = saved[start..]
        .replace("2000,", "2500,")
        .replace("purchased = 5", "purchased = 6");
    let workspace = |settings: &str| {
        let files = [
            ("seatwise.d/training.toml", settings.as_bytes()),
            (
                "examples/licenses.sample.csv",
                include_bytes!("../examples/licenses.sample.csv").as_slice(),
            ),
            (
                "seatwise.d/unrelated.toml",
                b"version=1\napplication='figma'\nworkspace='studio'\nconfig='missing.toml'",
            ),
        ];
        Workspace::from_files(files)
            .unwrap()
            .compare_pricing(day, "training", &proposed)
            .unwrap()
    };
    let report = workspace(saved);
    assert_eq!(report.invoice_profiles, ["training"]);
    for scenario in [&report.current, &report.proposed] {
        let t = &scenario.totals;
        assert_eq!((t.audited, t.changes, t.reviews, t.keeps), (5, 2, 1, 2));
        assert_eq!(t.currencies["USD"].next_month_savings_cents, -450);
    }
    let before = &report.current.totals.currencies["USD"];
    let after = &report.proposed.totals.currencies["USD"];
    let old = report.current.cost.as_ref().unwrap();
    let new = report.proposed.cost.as_ref().unwrap();
    assert_eq!(
        (old.next_month_cents, old.renewal_annual_cents),
        (11350, 93000)
    );
    assert_eq!(
        (new.next_month_cents, new.renewal_annual_cents),
        (15850, 109200)
    );
    assert_eq!(
        (
            before.current_monthly_cents,
            before.renewal_annual_savings_cents
        ),
        (10900, 37800)
    );
    assert_eq!(
        (
            after.current_monthly_cents,
            after.renewal_annual_savings_cents
        ),
        (15400, 75600)
    );
    let delta = report.difference.unwrap();
    assert_eq!(
        (
            delta.monthly_cents,
            delta.next_month_cents,
            delta.renewal_annual_cents
        ),
        (4500, 4500, 16200)
    );

    let unpriced = workspace(&saved[..start]);
    assert!(unpriced.current.totals.currencies.is_empty());
    assert!(unpriced.current.limitation.is_some() && unpriced.difference.is_none());
    assert_eq!(unpriced.proposed.totals, report.proposed.totals);
    let other = workspace(&saved.replace("USD", "EUR"));
    assert_eq!(other.current.totals.currencies["EUR"], *before);
    assert!(other.difference.is_none());
}

#[test]
fn reviewed_offer_rechecks_fresh_evidence_and_bills_only_accepted_changes() {
    use seatwise::apps::portfolio::{PricingReview, Workspace};

    let day = "2026-12-20".parse().unwrap();
    let workspace = Workspace::from_files([
        (
            "seatwise.d/training.toml",
            include_bytes!("../examples/custom.toml").as_slice(),
        ),
        (
            "examples/licenses.sample.csv",
            include_bytes!("../examples/licenses.sample.csv").as_slice(),
        ),
    ])
    .unwrap();
    let offer = workspace
        .pricing_template("training", false)
        .unwrap()
        .replace("monthly_cents = 2000", "monthly_cents = 2500")
        .replace("purchased = 5", "purchased = 6");
    let mut review = workspace.decision_template(day).unwrap();
    let (_, pending_pin) = review.sheet.export().unwrap();
    review
        .sheet
        .record("training", 3, Decision::Accepted, Some("case-3"))
        .unwrap();
    let (response, pin) = review.sheet.export().unwrap();
    let compare = |today, sheet_sha256: &str| {
        workspace.compare_decision_pricing(
            today,
            "training",
            &offer,
            PricingReview {
                audit_json: &review.audit_json,
                response: &response,
                sheet_sha256,
                hold_figma: false,
                include_access_loss: false,
            },
        )
    };
    assert!(compare(day, &pending_pin).is_err());
    assert!(compare("2026-12-22".parse().unwrap(), &pin).is_err());
    let result = compare("2026-12-21".parse().unwrap(), &pin).unwrap();
    let checked = result.decisions.unwrap();
    assert_eq!(checked.counts, review.sheet.counts());
    assert_eq!(checked.audit_sha256, review.sheet.audit_sha256());
    assert_eq!(checked.sheet_sha256, pin);
    assert_eq!(
        result.current.totals,
        workspace
            .preview_decisions(day, &review.audit_json, &review.sheet, false)
            .unwrap()
            .totals
    );
    assert_eq!(
        (result.proposed.totals.changes, result.proposed.totals.keeps),
        (1, 3)
    );
    let old = result.current.cost.unwrap();
    let new = result.proposed.cost.unwrap();
    assert_eq!(
        (old.next_month_cents, old.renewal_annual_cents),
        (10900, 87600)
    );
    assert_eq!(
        (new.next_month_cents, new.renewal_annual_cents),
        (15400, 103800)
    );
}

#[test]
fn compare_pricing_rebuilds_pool_minimums_from_every_saved_component() {
    use seatwise::apps::portfolio::Workspace;

    let day = "2026-12-20".parse().unwrap();
    let sample = include_str!("../examples/custom.toml");
    let member = |key: &str| {
        format!(
            "agreement='suite'\n{}{}",
            sample
                .split_once("[renewal]")
                .unwrap()
                .0
                .replace("\"sample\"", &format!("\"{key}\""))
                .replace("examples/licenses.sample.csv", &format!("{key}.csv")),
            sample[sample.find("[contract]").unwrap()..]
                .replace("fixed_monthly_cents = 1000", "fixed_monthly_cents = 0")
        )
    };
    let east = member("east");
    let west = member("west");
    let csv = include_str!("../examples/licenses.sample.csv");
    let other = csv.replace("@example.", "@west.example.");
    let saved = "id='suite'\ncurrency='USD'\nmembers=['custom/east','custom/west']\n\
        minimum_monthly_cents=15000\nfixed_monthly_cents=1000";
    let workspace = Workspace::from_files([
        ("seatwise.d/agreements/suite.toml", saved.as_bytes()),
        ("seatwise.d/first.toml", east.as_bytes()),
        ("seatwise.d/second.toml", west.as_bytes()),
        ("east.csv", csv.as_bytes()),
        ("west.csv", other.as_bytes()),
    ])
    .unwrap();
    let offer = "[agreement]\nid='suite'\ncurrency='USD'\nminimum_monthly_cents=15000\nfixed_monthly_cents=1000\n\
        [agreement.commitment]\ntiers=['custom/east/pro','custom/west/pro']\nminimum=10\nshortfall_monthly_cents=1000";
    let compare = |terms: &str| workspace.compare_pricing(day, "second", terms);
    let held = workspace
        .compare_pricing_unchanged(day, "second", offer)
        .unwrap();
    assert!(held.unchanged);
    assert_eq!(
        held.current.totals,
        workspace.preview(day, &[]).unwrap().totals
    );
    assert_eq!(held.proposed.totals.changes, 0);
    assert_eq!(held.proposed.totals.reviews, 2);
    assert_eq!(held.proposed.cost.unwrap().next_month_cents, 20800);
    assert_eq!(held.difference.unwrap().renewal_annual_cents, 24000);
    let pooled = format!(
        "{saved}\n{}",
        offer[offer.find("[agreement.commitment]").unwrap()..]
            .replace("agreement.commitment", "commitment")
    );
    let pooled = Workspace::from_files([
        ("seatwise.d/agreements/suite.toml", pooled.as_bytes()),
        ("seatwise.d/first.toml", east.as_bytes()),
        ("seatwise.d/second.toml", west.as_bytes()),
    ])
    .unwrap();
    let copy = pooled.pricing_template("first", true).unwrap();
    assert!(!copy.contains("members"));
    assert_eq!(
        compare(&copy).unwrap().proposed.totals,
        compare(offer).unwrap().proposed.totals
    );
    let report = compare(offer).unwrap();
    assert_eq!(report.invoice_profiles, ["first", "second"]);
    assert_eq!(report.current.totals, workspace.audit(day).unwrap().totals);
    let usd = &report.proposed.totals.currencies["USD"];
    assert_eq!(
        (usd.current_monthly_cents, usd.renewal_annual_savings_cents),
        (20800, 27600)
    );
    let diff = report.difference.unwrap();
    assert_eq!(
        (
            diff.monthly_cents,
            diff.next_month_cents,
            diff.renewal_annual_cents
        ),
        (0, 0, 30000)
    );
    for invalid in [
        offer.replace("suite", "other"),
        offer.replace("USD", "CAD"),
        offer.replace("custom/east/pro", "custom/east/missing"),
        offer.replace(
            "shortfall_monthly_cents=1000",
            "shortfall_monthly_cents=2000",
        ),
        offer.replace("id=", "members=['custom/west']\nid="),
        offer.replace("fixed_monthly_cents=1000", ""),
    ] {
        assert!(compare(&invalid).is_err());
    }
}

#[test]
fn compare_pricing_reuses_verified_meter_units_but_not_the_original_block_rate() {
    use seatwise::apps::portfolio::Workspace;

    let day = "2026-12-20".parse().unwrap();
    let saved = format!(
        "usage='usage.csv'\n{}\n[contract.meters]\n\
         credits={{basis='consumption',included=100,block_size=10,block_cents=55}}",
        include_str!("../examples/custom.toml")
    );
    let usage = "application,workspace,month,meter,basis,units\ncustom,sample,2026-11,credits,consumption,111\n";
    let compare = |offer: &str, reading: &str| {
        Workspace::from_files([
            ("seatwise.d/training.toml", saved.as_bytes()),
            (
                "examples/licenses.sample.csv",
                include_bytes!("../examples/licenses.sample.csv").as_slice(),
            ),
            ("usage.csv", reading.as_bytes()),
        ])
        .unwrap()
        .compare_pricing(day, "training", offer)
    };
    let copy = Workspace::from_files([("seatwise.d/training.toml", saved.as_bytes())])
        .unwrap()
        .pricing_template("training", false)
        .unwrap();
    assert!(!copy.contains("usage.csv") && !copy.contains("policy"));
    let baseline = compare(&copy, usage).unwrap();
    assert_eq!(baseline.current.totals, baseline.proposed.totals);
    assert_eq!(baseline.difference.unwrap().renewal_annual_cents, 0);
    let terms = saved[saved.find("[contract]").unwrap()..]
        .replace("block_cents=55", "block_cents=35")
        .replace(
            "[contract]",
            "[contract]\nproration={remaining_days=5,period_days=30}",
        );
    let report = compare(&terms, usage).unwrap();
    assert_eq!(report.current.usage.unwrap().consumption_cents, 110);
    assert_eq!(report.proposed.usage.unwrap().consumption_cents, 70);
    assert_eq!(report.proposed.prorated_top_up_cents, Some(75));
    let held = Workspace::from_files([
        ("seatwise.d/training.toml", saved.as_bytes()),
        (
            "examples/licenses.sample.csv",
            include_bytes!("../examples/licenses.sample.csv").as_slice(),
        ),
        ("usage.csv", usage.as_bytes()),
    ])
    .unwrap()
    .compare_pricing_unchanged("2027-01-10".parse().unwrap(), "training", &terms)
    .unwrap();
    assert_eq!(held.as_of, "2026-12-20");
    assert_eq!(held.proposed.usage.unwrap().consumption_cents, 70);
    assert_eq!(held.proposed.prorated_top_up_cents, Some(0));
    assert_eq!(held.proposed.cost.unwrap().next_month_cents, 10970);
    let delta = report.difference.unwrap();
    assert_eq!(
        (
            delta.monthly_cents,
            delta.next_month_cents,
            delta.renewal_annual_cents
        ),
        (-40, -40, -480)
    );
    for invalid in [
        terms.replace("credits", "calls"),
        terms.replace("consumption", "active_users"),
        terms.split("[contract.meters]").next().unwrap().to_owned(),
        format!("usage='another.csv'\n{terms}"),
    ] {
        assert!(compare(&invalid, usage).is_err());
    }
    let stale = compare(&terms, &usage.replace("2026-11", "2026-10")).unwrap();
    assert!(stale.difference.is_none());
    assert!(
        stale.current.totals.currencies.is_empty() && stale.proposed.totals.currencies.is_empty()
    );
}

#[test]
fn reviewed_quantities_find_the_spare_seat_without_choosing_a_person() {
    use seatwise::apps::portfolio::Workspace;

    let day = "2026-12-20".parse().unwrap();
    let workspace = Workspace::from_files([
        (
            "seatwise.d/training.toml",
            include_bytes!("../examples/custom.toml").as_slice(),
        ),
        (
            "examples/licenses.sample.csv",
            include_bytes!("../examples/licenses.sample.csv").as_slice(),
        ),
    ])
    .unwrap();
    let mut review = workspace.decision_template(day).unwrap();
    let compare = |sheet: &DecisionSheet| {
        workspace.compare_quantities(day, &review.audit_json, sheet, "training", "pro")
    };
    assert!(compare(&review.sheet).is_err());
    review
        .sheet
        .record("training", 3, Decision::Accepted, Some("case-3"))
        .unwrap();
    assert_eq!(compare(&review.sheet).unwrap().estimates.len(), 2);
    review
        .sheet
        .record("training", 2, Decision::Accepted, Some("case-2"))
        .unwrap();
    let original = review.sheet.to_json().unwrap();
    let report = compare(&review.sheet).unwrap();
    assert_eq!(report.best_renewal_quantity, 1);
    assert_eq!(report.best_without_increase, Some(1));
    assert_eq!(report.current_monthly_cents, 10900);
    assert_eq!(report.estimates.len(), 3);
    for (option, (renewal, extra, next, purchases)) in report.estimates.iter().zip([
        (27000, 0, 0, 0),
        (43200, 16200, 0, 0),
        (37800, 10800, -450, 1),
    ]) {
        assert_eq!(option.renewal_annual_savings_cents, renewal);
        assert_eq!(option.incremental_annual_savings_cents, extra);
        assert_eq!(option.next_month_savings_cents, next);
        assert_eq!(option.destination_purchases, purchases);
    }
    assert_eq!(review.sheet.to_json().unwrap(), original);
}

#[test]
fn quantity_mix_competes_for_one_destination_and_limits_the_full_grid() {
    use seatwise::apps::{contracts::AllocationLimit, portfolio::Workspace};
    let day = "2026-12-20".parse().unwrap();
    let compare = |counts: &[usize], tiers: &[&str], maximum: usize| {
        let mut settings = format!(
            "version=1\napplication='custom'\nworkspace='desk'\n\
            as_of='2026-12-20'\ncsv='roster.csv'\npolicy.owner='manual'\npolicy.max_changes=500\n\
            policy.licenses.basic.inactive='keep'\ncontract.currency='USD'\ncontract.model='prepaid'\n\
            contract.tiers.basic={{monthly_cents=500,purchased=1,maximum={maximum}}}\n"
        );
        let mut csv = String::from("email,license,protected,assigned_on,last_active\n");
        for ((tier, price), count) in [("pro", 2000), ("plus", 3500), ("other", 1000)]
            .into_iter()
            .zip(counts)
        {
            settings.push_str(&format!(
                "policy.licenses.{tier}={{inactive='downgrade',target='basic'}}\n\
                contract.tiers.{tier}={{monthly_cents={price},purchased={count}}}\n"
            ));
            for n in 0..*count {
                csv.push_str(&format!(
                    "{tier}{n}@example.com,{tier},false,2020-01-01,2020-02-02\n"
                ));
            }
        }
        let workspace = Workspace::from_files([
            ("seatwise.d/desk.toml", settings.as_bytes()),
            ("roster.csv", csv.as_bytes()),
        ])
        .unwrap();
        let mut review = workspace.decision_template(day).unwrap();
        for record in 2..2 + counts.iter().sum::<usize>() {
            review
                .sheet
                .record("desk", record, Decision::Accepted, Some("case-3"))
                .unwrap();
        }
        let original = review.sheet.to_json().unwrap();
        let result =
            workspace.compare_quantity_mix(day, &review.audit_json, &review.sheet, "desk", tiers);
        assert_eq!(original, review.sheet.to_json().unwrap());
        result
    };
    let tiers = ["pro", "plus"];
    let mix = compare(&[1, 1], &tiers, 1).unwrap();
    assert!(mix.require_all().is_err());
    assert_eq!(mix.best_renewal_quantities, [0, 1]);
    assert_eq!(mix.best_without_increase.unwrap(), [0, 1]);
    assert_eq!(mix.current_monthly_cents, 6000);
    assert_eq!(mix.estimates.len(), 3);
    for (estimate, (q, annual)) in
        mix.estimates
            .iter()
            .zip([([0, 0], 6000), ([0, 1], 42000), ([1, 0], 24000)])
    {
        assert_eq!(estimate.quantities, q);
        assert_eq!(estimate.total.renewal_annual_savings_cents, annual);
        assert_eq!(
            estimate.total.incremental_annual_savings_cents,
            annual - 6000
        );
        assert_eq!(estimate.total.next_month_savings_cents, 0);
        assert_eq!(estimate.total.destination_purchases, 0);
    }
    assert_eq!(mix.above_cap.len(), 1);
    assert_eq!(mix.above_cap[0].quantities, [1, 1]);
    assert_eq!(mix.above_cap[0].limit, AllocationLimit::Tier);
    let uncapped = compare(&[1, 1], &tiers, 2).unwrap();
    uncapped.require_all().unwrap();
    assert_eq!(uncapped.best_renewal_quantities, [1, 1]);
    assert_eq!(uncapped.best_without_increase.unwrap(), [0, 1]);
    assert_eq!(uncapped.estimates[3].total.destination_purchases, 1);
    assert_eq!(uncapped.estimates[3].total.next_month_savings_cents, -500);
    let three = compare(&[1, 2, 1], &["plus", "other", "pro"], 4).unwrap();
    assert_eq!(three.estimates.len(), 12);
    assert_eq!(three.estimates[11].quantities, [2, 1, 1]);
    assert_eq!(three.estimates[11].total.destination_purchases, 3);
    assert_eq!(three.best_without_increase.unwrap(), [1, 0, 0]);
    assert!(compare(&[1, 1, 2], &tiers, 1).is_err()); // The fixed changes alone exceed the cap.
    assert!(compare(&[1, 1], &[], 1).is_err());
    assert_eq!(compare(&[63, 63], &tiers, 1).unwrap().above_cap.len(), 4093);
    assert!(compare(&[63, 64], &tiers, 1).unwrap_err().contains("4096"));
}

#[test]
fn collection_calendar_propagates_same_day_constraints_through_linked_editions() {
    use seatwise::apps::portfolio::Workspace;

    let day = "2027-01-01".parse().unwrap();
    let east = "version=1\napplication='microsoft-365'\nworkspace='east'\n\
        account='10000000-0000-0000-0000-000000000001'\n\
        [policy]\nplan='spe-e3'\ncoverage_days=120\nlicenses.seat.inactive='review'\n\
        signals=['last_exchange','last_teams','last_sharepoint','last_onedrive','last_other_use']";
    let west = east.replace("east", "west").replace("spe-e3", "spe-e5");
    let linked = format!(
        "{east}\n[required_by.assistant]\napplication='microsoft-365-copilot'\n\
        workspace='ai'\nlicense='copilot'\nbase='seat'"
    );
    let addon = "version=1\napplication='microsoft-365-copilot'\nworkspace='ai'\n\
        account='10000000-0000-0000-0000-000000000001'\nscheduled_day='yesterday'\n\
        policy.licenses.copilot.inactive='remove_addon'";
    let conflict = format!("scheduled_day='today'\n{west}");
    for (profile, blocked) in [(&west, false), (&conflict, true)] {
        let host = Workspace::from_files([
            ("seatwise.d/east.toml", linked.as_bytes()),
            ("seatwise.d/west.toml", profile.as_bytes()),
            ("seatwise.d/assistant.toml", addon.as_bytes()),
            (
                "seatwise.d/outside.toml",
                b"version=1\napplication='custom'\nworkspace='training'\n[policy]",
            ),
        ])
        .unwrap();
        let plan = host.collection_calendar(day, None).unwrap();
        assert_eq!(plan.has_conflicts(), blocked);
        assert_eq!(plan.profiles["outside"].dates.len(), 2);
        assert_eq!(plan.profiles["outside"].same_day_group, None);
        for key in ["east", "west", "assistant"] {
            let row = &plan.profiles[key];
            assert_eq!(row.same_day_group, Some("assistant"));
            assert_eq!(row.dates.is_empty(), blocked);
            if !blocked && key != "assistant" {
                assert_eq!(row.dates.len(), 1);
                let previous = &row.dates["2026-12-31"];
                assert_eq!(previous.formats, ["microsoft-licenses"]);
                assert!(previous.inventory_reader.is_none());
            }
        }
        let exact = host.collection_calendar(day, Some(day)).unwrap();
        assert!(exact.has_conflicts());
        assert!(exact.profiles["west"].dates.is_empty());
        assert_eq!(exact.profiles["outside"].dates.len(), 1);
    }
    let host = Workspace::from_files([("seatwise.d/east.toml", east.as_bytes())]).unwrap();
    let plan = host.collection_calendar(day, None).unwrap();
    let today = &plan.profiles["east"].dates["2027-01-01"];
    assert_eq!(today.inventory_reader, Some("microsoft-licenses"));
    assert!(today.api_signal.is_none());
}

#[test]
fn collection_calendar_separates_shared_pricing_from_required_dates() {
    use seatwise::apps::portfolio::Workspace;

    let date = "2026-12-20".parse().unwrap();
    let east = "version=1\napplication='custom'\nworkspace='east'\nagreement='suite'\n\
        scheduled_day='today'\npolicy.licenses.pro.inactive='review'\n\
        contract.currency='USD'\ncontract.model='per_assignment'\ncontract.tiers.pro.monthly_cents=2000";
    let west = east
        .replace("east", "west")
        .replace("scheduled_day='today'\n", "");
    let conflict = format!("scheduled_day='yesterday'\n{west}");
    for (profile, expected) in [(&west, vec!["2026-12-20"]), (&conflict, vec![])] {
        let host = Workspace::from_files([
            ("seatwise.d/east.toml", east.as_bytes()),
            ("seatwise.d/west.toml", profile.as_bytes()),
            (
                "seatwise.d/agreements/suite.toml",
                b"id='suite'\ncurrency='USD'\nmembers=['custom/east','custom/west']",
            ),
        ])
        .unwrap();
        let plan = host.collection_calendar(date, None).unwrap();
        assert!(!plan.has_conflicts());
        for row in plan.profiles.values() {
            assert_eq!(row.same_day_group, None);
            assert_eq!(row.shared_invoice_dates.as_ref().unwrap(), &expected);
        }
    }
}

#[test]
fn invoice_quantities_share_the_cap_but_not_the_destination_inventory() {
    use seatwise::apps::{contracts::AllocationLimit, portfolio::Workspace};

    let day = "2026-12-20".parse().unwrap();
    let compare = |requested: &[(&str, &[&str])], maximum: u32, spare: u32, west_date: &str| {
        let terms = format!(
            "id='suite'\ncurrency='USD'\nfixed_monthly_cents=200\n\
            members=['custom/east','custom/west','custom/held']\n\
            [commitment]\nmaximum={maximum}\n\
            tiers=['custom/east/pro','custom/west/pro','custom/east/basic','custom/west/basic']"
        );
        let mut files = BTreeMap::from([("seatwise.d/agreements/suite.toml".to_owned(), terms)]);
        for (key, price, stock) in [
            ("east", 2000, spare),
            ("west", 3500, 0),
            ("held", 1000, 0),
            ("outside", 1500, 0),
        ] {
            let date = if key == "west" {
                west_date
            } else {
                "2026-12-20"
            };
            let binding = if key == "outside" {
                ""
            } else {
                "agreement='suite'\n"
            };
            files.insert(format!("seatwise.d/{key}.toml"), format!(
                "version=1\napplication='custom'\nworkspace='{key}'\nas_of='{date}'\ncsv='{key}.csv'\n{binding}\
                policy.owner='manual'\npolicy.licenses.basic.inactive='keep'\n\
                policy.licenses.pro={{inactive='downgrade',target='basic'}}\n\
                contract.currency='USD'\ncontract.model='prepaid'\n\
                contract.tiers.pro={{monthly_cents={price},purchased=1}}\n\
                contract.tiers.basic={{monthly_cents=500,purchased={stock}}}"
            ));
            files.insert(format!("{key}.csv"), format!(
                "email,license,protected,assigned_on,last_active\n{key}@example.com,pro,false,2020-01-01,2020-02-02\n"
            ));
        }
        let workspace = Workspace::from_files(
            files
                .iter()
                .map(|(path, bytes)| (path.as_str(), bytes.as_bytes())),
        )
        .unwrap();
        let mut review = workspace.decision_template(day).unwrap();
        for key in ["east", "west", "outside"] {
            review
                .sheet
                .record(key, 2, Decision::Accepted, Some("case-7"))
                .unwrap();
        }
        workspace.compare_invoice_mix(day, &review.audit_json, &review.sheet, requested)
    };
    let east = ("east", &["pro"][..]);
    let west = ("west", &["pro"][..]);
    let both = [east, west];
    let date = "2026-12-20";
    let invoice = compare(&both, 3, 0, date).unwrap();
    assert_eq!(invoice.source_members, [1, 2]);
    let mix = invoice.comparison;
    assert_eq!(mix.subscriptions, 3);
    assert_eq!(mix.current_monthly_cents, 6700);
    assert_eq!(mix.best_renewal_quantities, [0, 1]);
    assert_eq!(mix.best_without_increase, Some(vec![0, 0]));
    assert_eq!(mix.estimates.len(), 3);
    assert_eq!(mix.estimates[1].total.renewal_annual_savings_cents, 36000);
    assert_eq!(mix.estimates[2].total.renewal_annual_savings_cents, 18000);
    assert_eq!(mix.above_cap[0].quantities, [1, 1]);
    assert_eq!(mix.above_cap[0].limit, AllocationLimit::Agreement);
    assert!(mix.require_all().is_err());

    let roomy = compare(&both, 4, 0, date).unwrap().comparison;
    roomy.require_all().unwrap();
    assert_eq!(roomy.estimates[3].total.destination_purchases, 2);
    assert_eq!(roomy.estimates[3].total.next_month_savings_cents, -1000);
    let local = compare(&[west, east], 4, 1, date).unwrap().comparison;
    assert_eq!(local.best_without_increase, Some(vec![0, 1]));
    assert_eq!(local.estimates[2].total.destination_purchases, 1);
    assert_eq!(local.estimates[3].total.destination_purchases, 1);
    assert!(compare(&[east, ("outside", &["pro"])], 4, 0, date).is_err());
    assert!(compare(&[east, east], 4, 0, date).is_err());
    assert!(compare(&[east, ("held", &["pro"])], 4, 0, date).is_err());
    assert!(compare(&both, 4, 0, "2026-12-19").is_err());
    assert!(compare(&[], 4, 0, date).is_err());
}

#[test]
fn feasible_quantities_require_a_priced_baseline_and_distinguish_contract_limits() {
    use seatwise::apps::{contracts::AllocationLimit, portfolio::Workspace};

    let day = "2026-12-20".parse().unwrap();
    let sample = include_str!("../examples/custom.toml");
    let check = |profile: &str, usage: &[u8]| {
        let workspace = Workspace::from_files([
            ("seatwise.d/training.toml", profile.as_bytes()),
            ("usage.csv", usage),
            (
                "examples/licenses.sample.csv",
                include_bytes!("../examples/licenses.sample.csv").as_slice(),
            ),
        ])
        .unwrap();
        let mut request = workspace.decision_template(day).unwrap();
        for record in [2, 3] {
            request
                .sheet
                .record("training", record, Decision::Accepted, Some("case-5"))
                .unwrap();
        }
        let audit = &request.audit_json;
        let sheet = &request.sheet;
        assert!(
            workspace
                .compare_quantities(day, audit, sheet, "training", "pro")
                .is_err()
        );
        let original = sheet.to_json().unwrap();
        let result = workspace.compare_feasible_quantities(day, audit, sheet, "training", "pro");
        assert_eq!(original, sheet.to_json().unwrap());
        result
    };
    let compare = |profile: &str| check(profile, b"");
    let capped = sample.replace("maximum = 5", "maximum = 2");
    let pooled = format!("{sample}\n[contract.commitment]\ntiers=['pro','basic']\nmaximum=7\n");
    for (profile, limit) in [
        (&capped, AllocationLimit::Tier),
        (&pooled, AllocationLimit::Subscription),
    ] {
        let report = compare(profile).unwrap();
        assert_eq!(report.above_cap.len(), 1);
        assert_eq!(report.above_cap[0].quantity, 2);
        assert_eq!(report.above_cap[0].limit, limit);
        let priced = report.comparison;
        assert_eq!(priced.estimates.len(), 2);
        assert_eq!(priced.best_renewal_quantity, 1);
        assert_eq!(priced.best_without_increase, Some(1));
        assert_eq!(priced.estimates[1].incremental_annual_savings_cents, 16200);
    }
    let growth = capped.replace("maximum = 2", "maximum = 2, planned_additions = 1");
    let held = compare(&growth).unwrap();
    assert_eq!(held.comparison.best_renewal_quantity, 0);
    assert_eq!(held.above_cap.len(), 2);
    assert!(compare(&growth.replace("additions = 1", "additions = 2")).is_err());
    assert!(compare(&capped.replace("purchased = 5", "purchased = 3")).is_err());
    assert!(compare(&capped.replace("monthly_cents = 500", "monthly_cents = 2000")).is_err());
    let metered = format!(
        "usage='usage.csv'\n{capped}\n[contract.meters]\n\
         credits={{basis='consumption', included=100, block_size=10, block_cents=55}}\n"
    );
    let usage = b"application,workspace,month,meter,basis,units\ncustom,sample,2026-11,credits,consumption,111\n";
    let priced = check(&metered, usage).unwrap().comparison;
    assert_eq!(priced.current_monthly_cents, 11010);
    assert_eq!(priced.estimates[0].renewal_annual_savings_cents, 27000);
    assert_eq!(priced.estimates[1].renewal_annual_savings_cents, 43200);
    assert!(check(&metered, b"application,workspace,month,meter,basis,units\n").is_err());
    assert!(check(&metered, &usage.repeat(2)).is_err());
}

#[test]
fn okta_group_checks_one_tier_across_independently_paged_members_and_accounts() {
    use seatwise::apps::portfolio::Workspace;

    let profile = b"version=1\napplication='custom'\nworkspace='studio'\naccount='studio1'\n\
        csv='people.csv'\nas_of='2026-12-20'\ngrants={assignments='groups.csv',memberships='members.csv'}\n\
        [policy]\nowner='okta'\nlicenses.pro.inactive='review'";
    let people = b"account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active\n\
        studio1,u1,rae@example.org,pro,2025-01-01,true,example-studio.okta.com,00uFirst,\n\
        studio1,u2,jo@example.org,pro,2025-01-01,false,example-studio.okta.com,00uSecond,2026-12-01\n";
    let groups = b"as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-12-20,example-studio.okta.com,00gDesign,okta,group,custom,studio,pro\n";
    let members = b"as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-12-20,example-studio.okta.com,00gDesign,00uFirst,rae@example.org,false\n\
        2026-12-20,example-studio.okta.com,00gDesign,00uSecond,jo@example.org,false\n";
    let host = Workspace::from_files([
        ("seatwise.d/studio.toml", profile.as_slice()),
        ("people.csv", people.as_slice()),
        ("groups.csv", groups.as_slice()),
        ("members.csv", members.as_slice()),
    ])
    .unwrap();
    let map = b"version=1\napplication='custom'\nworkspace='studio'\naccount='studio1'\n\
        domain='example-studio.okta.com'\napp_id='0oaStudio'\nattribute='edition'\ntiers.pro='Paid'";
    let report = r#"{
        "kind":"okta_groups","version":1,"as_of":"2026-12-20","domain":"example-studio.okta.com","app_id":"0oaStudio",
        "complete":true,"total":1,"pages":[{"has_more":false,"value":[{"id":"00gDesign","priority":1,"profile":{"edition":"Paid"}}]}],
        "groups":[{"id":"00gDesign","type":"OKTA_GROUP","apps":["0oaStudio"],"roles":[],"rules":[],"push_mappings":[],
            "dedicated":true,"complete":true,"total":2,"pages":[
                {"has_more":true,"value":[{"id":"00uSecond","status":"ACTIVE","rules":[]}]},
                {"has_more":false,"value":[{"id":"00uFirst","status":"ACTIVE","rules":[]}]}]}],
        "users":{"kind":"okta_app_users","version":1,"as_of":"2026-12-20","domain":"example-studio.okta.com",
            "app":{"id":"0oaStudio","status":"ACTIVE"},"complete":true,"total":2,"pages":[
                {"has_more":true,"value":[{"id":"00uFirst","externalId":"u1","scope":"GROUP","status":"ACTIVE","syncState":"SYNCHRONIZED","profile":{"edition":"Paid"}}]},
                {"has_more":false,"value":[{"id":"00uSecond","externalId":"u2","scope":"GROUP","status":"PROVISIONED","syncState":"SYNCHRONIZED","profile":{"edition":"Paid"}}]}]}
    }"#;
    let check = |data: &str| {
        host.compare_okta_groups(
            "studio",
            "2026-12-20".parse().unwrap(),
            map,
            data.as_bytes(),
        )
    };
    let counts = check(report).unwrap();
    assert!(counts.reconciled());
    assert_eq!(counts.matched, 2);
    let counts = check(&report.replace("\"u1\"", "\"other\"")).unwrap();
    assert_eq!((counts.matched, counts.different_account), (1, 1));
    assert!(!counts.reconciled());
    assert!(check(&report.replace("00uSecond", "00uFIRST")).is_err());
}

#[test]
fn entra_group_export_matches_two_pages_by_object_id_instead_of_roster_order() {
    use seatwise::apps::portfolio::Workspace;

    let profile = b"version=1\napplication='custom'\nworkspace='studio'\naccount='studio1'\n\
        csv='people.csv'\nas_of='2026-12-20'\ngrants={assignments='groups.csv',memberships='members.csv'}\n\
        [policy]\nowner='entra'\nlicenses.pro.inactive='review'";
    let people = b"account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active\n\
        studio1,u1,rae@example.org,pro,2025-01-01,true,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb,\n\
        studio1,u2,jo@example.org,pro,2025-01-01,false,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,cccccccc-cccc-cccc-cccc-cccccccccccc,2026-12-01\n";
    let groups = b"as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee,entra,group,custom,studio,pro\n";
    let members = b"as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee,bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb,rae@example.org,false\n\
        2026-12-20,aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa,eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee,cccccccc-cccc-cccc-cccc-cccccccccccc,jo@example.org,false\n";
    let host = Workspace::from_files([
        ("seatwise.d/studio.toml", profile.as_slice()),
        ("people.csv", people.as_slice()),
        ("groups.csv", groups.as_slice()),
        ("members.csv", members.as_slice()),
    ])
    .unwrap();
    let map = b"version=1\napplication='custom'\nworkspace='studio'\naccount='studio1'\n\
        tenant_id='aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa'\nservice_principal_id='dddddddd-dddd-dddd-dddd-dddddddddddd'\n\
        roles.pro={id='11111111-1111-1111-1111-111111111111',value='Studio.Pro'}";
    let report = r##"{
        "kind":"entra_groups","version":1,
        "roles":{"kind":"entra_app_roles","version":1,"as_of":"2026-12-20","complete":true,"total":1,
            "tenant_id":"aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa",
            "service_principal":{"id":"dddddddd-dddd-dddd-dddd-dddddddddddd","servicePrincipalType":"Application",
                "accountEnabled":true,"appRoleAssignmentRequired":true,
                "appRoles":[{"id":"11111111-1111-1111-1111-111111111111","value":"Studio.Pro","isEnabled":true,"allowedMemberTypes":["User"]}]},
            "pages":[{"has_more":false,"value":[{"id":"role1","principalType":"Group","principalId":"eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee","resourceId":"dddddddd-dddd-dddd-dddd-dddddddddddd","appRoleId":"11111111-1111-1111-1111-111111111111","deletedDateTime":null}]}]},
        "groups":[{
            "properties":{"id":"eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee","securityEnabled":true,"mailEnabled":false,
                "groupTypes":[],"assignedLicenses":[],"isAssignableToRole":null,"isManagementRestricted":false,
                "visibility":"Private","onPremisesSyncEnabled":null,"onPremisesSecurityIdentifier":null,
                "membershipRule":null,"membershipRuleProcessingState":null},
            "appRoleAssignments":[{"id":"role1","principalType":"Group","principalId":"eeeeeeee-eeee-eeee-eeee-eeeeeeeeeeee","resourceId":"dddddddd-dddd-dddd-dddd-dddddddddddd","appRoleId":"11111111-1111-1111-1111-111111111111","deletedDateTime":null}],
            "memberOf":[],"dedicated":true,"service_principals_checked":true,"complete":true,"total":2,
            "pages":[{"has_more":true,"value":[{"@odata.type":"#microsoft.graph.user","id":"cccccccc-cccc-cccc-cccc-cccccccccccc"}]},
                     {"has_more":false,"value":[{"@odata.type":"#microsoft.graph.user","id":"bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"}]}]
        }]
    }"##;
    let check = |data: &str| {
        host.compare_entra_groups(
            "studio",
            "2026-12-20".parse().unwrap(),
            map,
            data.as_bytes(),
        )
    };
    let counts = check(report).unwrap();
    assert!(counts.reconciled());
    assert_eq!(counts.matched, 2);
    let guarded = format!(
        "{}\n[group_check]\nmap='map.toml'\nreport_inbox='evidence'\n\
        map_sha256='62439b717bdf21f3417888c4c3c3bde60d45a4eb14657964525934605c24fd71'",
        std::str::from_utf8(profile).unwrap()
    );
    let saved = Workspace::from_files([
        ("seatwise.d/studio.toml", guarded.as_bytes()),
        ("people.csv", people.as_slice()),
        ("groups.csv", groups.as_slice()),
        ("members.csv", members.as_slice()),
        ("map.toml", map.as_slice()),
        ("evidence/assignments-2026-12-20.json", report.as_bytes()),
        ("evidence/assignments-2026-12-21.json", b"incomplete"),
    ])
    .unwrap();
    let run_date = "2026-12-21".parse().unwrap();
    assert!(
        saved
            .compare_saved_groups("studio", run_date)
            .unwrap()
            .reconciled()
    );
    // Independent directory and provider vector for the dated report above.
    saved
        .run_schedule_with_ownership_pin(
            run_date,
            Default::default(),
            "b4c2b2adb4afac7e129b3c3f68f61e992dc7a75147c2d089016f92999fc3ed8a",
        )
        .unwrap();
    let changed = report.replace(
        "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb",
        "ffffffff-ffff-ffff-ffff-ffffffffffff",
    );
    let counts = check(&changed).unwrap();
    assert!(!counts.reconciled());
    assert_eq!(
        (counts.matched, counts.missing, counts.unexpected),
        (1, 1, 1)
    );
    assert!(check(&report.replace("\"has_more\":true", "\"has_more\":false")).is_err());
}

#[test]
fn capacity_history_binds_both_credit_readings_to_the_same_pool() {
    use seatwise::apps::capacity::{Batch, Movement};

    let terms = b"version=1\napplication='workday'\naccount='pool42'\nplan='flex-credits'\n\
        unit='flex_credit'\nstarts_on='2026-04-01'\nends_before='2027-04-01'\npurchased=1000\n";
    let previous = r#"{
        "kind":"capacity_statement","version":1,"application":"workday",
        "account":"pool42","plan":"flex-credits","unit":"flex_credit",
        "starts_on":"2026-04-01","ends_before":"2027-04-01","as_of":"2026-11-30",
        "cumulative":true,"complete":true,"observed":700
    }"#;
    let current = previous
        .replace("2026-11-30", "2026-12-20")
        .replace("700", "810");
    let day = "2026-12-20".parse().unwrap();
    let check = |date: &str, earlier: &str| {
        Batch::new(day, day).with_history(
            "workday",
            terms,
            date.parse().unwrap(),
            earlier.as_bytes(),
            current.as_bytes(),
        )
    };
    let start = "2026-11-30";
    let report = check(start, previous).unwrap().finish().unwrap();
    assert_eq!(report.contracts[0].comparison.below_purchase, 190);
    assert_eq!(
        report.contracts[0].movement,
        Some(Movement::Cumulative {
            previous_observed: 700,
            additional_consumed: 110,
        })
    );
    for (from, to) in [
        ("pool42", "pool24"),
        ("2026-04-01", "2026-03-01"),
        (start, "2026-11-29"),
        ("\"complete\":true", "\"complete\":false"),
        ("700", "811"),
    ] {
        assert!(check(start, &previous.replace(from, to)).is_err());
    }
    for date in ["2026-03-31", "2026-12-20", "2026-12-21"] {
        assert!(check(date, &previous.replace(start, date)).is_err());
    }
}

fn directory_fixture() -> (&'static [u8], &'static [u8], &'static [u8]) {
    // Minimal v2 bundle and v3 snapshot. The pins were calculated outside
    // Seatwise with compact snapshot JSON and sorted, two-space receipt JSON.
    let work = br#"{
  "kind": "manual_portfolio_review_only",
  "version": 2,
  "worklists": {
    "studio": {
      "items": [
        {
          "access_loss_review": false,
          "action": "downgrade",
          "grant": "group",
          "license": "pro",
          "owner": "okta",
          "record": 2,
          "target": "basic"
        }
      ],
      "kind": "manual_review_only",
      "profile": "studio",
      "review_id": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
      "selected_scenario": {
        "application": "custom",
        "as_of": "2026-12-20",
        "audited": 2,
        "changes": 1,
        "workspace": "studio"
      },
      "version": 2
    }
  }
}"#;
    let before = concat!(
        r#"{"kind":"directory_group_snapshot","version":3,"captured_on":"2026-12-20","#,
        r#""worklist_sha256":"39aab3db08b41f4e580dd2c9dde674eb72d874ee49258ea44d837fd55414c280","#,
        r#""decisions":{"audit_sha256":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","#,
        r#""sheet_sha256":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"},"all":true,"#,
        r#""profiles":{"studio":{"review_id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","#,
        r#""inventory_date":"2026-12-20","baseline":{"application":"custom","workspace":"studio","account":"team42","#,
        r#""users":{"app-1":{"email_sha256":"615518ce5083c189e230efa4bf79b6bdac365881892e99afd63161aee6a9bf8a","#,
        r#""assignments":[{"record":2,"license":"pro","action":"downgrade","target":"basic"}]},"#,
        r#""app-2":{"email_sha256":"b67a5fa00693b425e0b8a44c0d3ac57aa75e694dd4ca0120f3436bb75108e33b","#,
        r#""assignments":[{"record":3,"license":"basic","action":null,"target":null}]}}},"#,
        r#""directory":{"owner":"okta","authority_id":"west","groups":{"basic":"group-basic","pro":"group-pro"},"#,
        r#""subjects":{"app-1":"person-1","app-2":"person-2"}}}}}"#,
    ).as_bytes();
    let app =
        b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,studio,team42,2026-12-20,app-1,lea@example.com,pro,false,true,false\n\
        custom,studio,team42,2026-12-20,app-1,lea@example.com,basic,true,true,false\n\
        custom,studio,team42,2026-12-20,app-2,ira@example.com,basic,true,true,false\n";
    (work, before, app)
}

fn direct_fixture() -> (String, String, &'static [u8], &'static str, String) {
    // The same two seats, independently encoded as personal grants, not groups.
    let (work, original, app) = directory_fixture();
    let work = std::str::from_utf8(work)
        .unwrap()
        .replace("\"group\"", "\"direct\"");
    let original = std::str::from_utf8(original)
        .unwrap()
        .replace(
            r#""directory_group_snapshot","version":3"#,
            r#""directory_direct_snapshot","version":4"#,
        )
        .replace(
            "39aab3db08b41f4e580dd2c9dde674eb72d874ee49258ea44d837fd55414c280",
            "5873be8be6d9aee1d6d6d6b39e0ffdc874073839d95fa1963f65ab8c2ba87c3a",
        )
        .replace(
            r#""groups":{"basic":"group-basic","pro":"group-pro"}"#,
            r#""direct_grants":{"app-1":"grant-a","app-2":"grant-b"}"#,
        );
    let before = concat!(
        r#"{"kind":"directory_direct_observations","version":1,"#,
        r#""snapshot_sha256":"014113fad7aaa15cf2c288132f0a1b66dfc815f9f2e42ec8608c9e35111840b9","#,
        r#""as_of":"2026-12-20","application":"custom","workspace":"studio","account":"team42","#,
        r#""owner":"okta","authority_id":"west","complete":true,"supports_in_place":true,"observations":["#,
        r#"{"user_id":"app-1","directory_user_id":"person-1","identity_active":true,"app_assigned":true,"#,
        r#""admin":false,"direct_only":true,"isolated":true,"grant_ids":["grant-a"],"#,
        r#""direct_licenses":["pro"],"effective_licenses":["pro"]},"#,
        r#"{"user_id":"app-2","directory_user_id":"person-2","identity_active":true,"app_assigned":true,"#,
        r#""admin":false,"direct_only":true,"isolated":true,"grant_ids":["grant-b"],"#,
        r#""direct_licenses":["basic"],"effective_licenses":["basic"]}]}"#,
    );
    let seats = std::str::from_utf8(app)
        .unwrap()
        .replace("pro,false", "pro,true")
        .replacen("basic,true", "basic,false", 1);
    (work, original, app, before, seats)
}

#[test]
fn direct_directory_receipt_replays_a_stale_effective_tier_without_a_workspace() {
    use seatwise::apps::verification::Replay;

    let (work, original, app, before, seats) = direct_fixture();
    let pin = "014113fad7aaa15cf2c288132f0a1b66dfc815f9f2e42ec8608c9e35111840b9";
    let after = before.replace(
        r#"["pro"],"effective_licenses":["pro"]"#,
        r#"["basic"],"effective_licenses":["basic","pro"]"#,
    );
    let day = "2026-12-20".parse().unwrap();
    let snapshot =
        Snapshot::parse_pinned(original.as_bytes(), pin, work.as_bytes(), None, day, day).unwrap();
    let (receipt, digest) = snapshot
        .compare_direct(app, after.as_bytes())
        .unwrap()
        .export()
        .unwrap();
    // Independent sorted, two-space JSON digests for the v8 receipt and v1 review.
    assert_eq!(
        digest,
        "25344b4c3e66c2f6d0316516853d9e3261b79f60123f5f1eccff7b9f0dd8f7b0"
    );
    let review = "055a8ca83c20106d369bc3d66650c7323a3b3179572a25084d63b297e33483f2";
    let replay = Replay::parse_pinned(
        original.as_bytes(),
        pin,
        work.as_bytes(),
        &receipt,
        &digest,
        "2027-03-01".parse().unwrap(),
    )
    .unwrap();
    let result = replay
        .check_direct_with_review(
            app,
            after.as_bytes(),
            seats.as_bytes(),
            before.as_bytes(),
            review,
        )
        .unwrap();
    assert_eq!(result.applications["custom"].selected.differs, 1);
    assert_eq!(
        result.applications["custom"]
            .unselected
            .as_ref()
            .unwrap()
            .matched,
        1
    );
}

#[test]
fn direct_handoff_reproduces_an_independent_provider_binding_without_a_workspace() {
    use seatwise::apps::verification::{ProviderEvidence, ProviderHandoff, Replay};

    let (work, original, app, before, seats) = direct_fixture();
    let adapt = |input: &str| {
        input
            .replace("west", "example-studio.okta.com")
            .replace("person-1", "00uFirst")
            .replace("person-2", "00uSecond")
    };
    let original = adapt(&original);
    let pin = "c5e4eade1ec4a8655b7b65c3d50a853c3e1f03975b0c188b1ddb03232fc48a70";
    let before = adapt(before).replace(
        "014113fad7aaa15cf2c288132f0a1b66dfc815f9f2e42ec8608c9e35111840b9",
        pin,
    );
    let after = before.replace("[\"pro\"]", "[\"basic\"]");
    let day = "2026-12-20".parse().unwrap();
    let snapshot =
        Snapshot::parse_pinned(original.as_bytes(), pin, work.as_bytes(), None, day, day).unwrap();
    let (receipt, digest) = snapshot
        .compare_direct(app, after.as_bytes())
        .unwrap()
        .export()
        .unwrap();
    let replay = Replay::parse_pinned(
        original.as_bytes(),
        pin,
        work.as_bytes(),
        &receipt,
        &digest,
        "2027-03-01".parse().unwrap(),
    )
    .unwrap();
    let map = b"version=1\napplication='custom'\nworkspace='studio'\naccount='team42'\n\
        domain='example-studio.okta.com'\napp_id='0oaStudio'\nattribute='edition'\n\
        tiers.pro='Pro'\ntiers.basic='Basic'";
    let prior = concat!(
        r#"{"kind":"okta_app_users","version":1,"as_of":"2026-12-20","domain":"example-studio.okta.com","#,
        r#""app":{"id":"0oaStudio","status":"ACTIVE"},"complete":true,"total":2,"pages":[{"has_more":false,"value":["#,
        r#"{"id":"00uFirst","externalId":"app-1","scope":"USER","status":"ACTIVE","syncState":"SYNCHRONIZED","profile":{"edition":"Pro"}},"#,
        r#"{"id":"00uSecond","externalId":"app-2","scope":"USER","status":"ACTIVE","syncState":"SYNCHRONIZED","profile":{"edition":"Basic"}}]}]}"#,
    );
    let post = prior.replace("\"Pro\"", "\"Basic\"");
    // Frozen independently of the workspace emitter, including the v1 prefix and NUL.
    let pins = ProviderHandoff {
        review_sha256: "f03c0a3843d5434db9fb7b5c4c864b64f4884e758ab4a2bcaaad825a64aaab97".into(),
        handoff_sha256: "6d66a72b872c008f78495e811c6b9e43e77f24d230272ea238d4bf182eb221a7".into(),
    };
    let result = replay
        .check_provider_handoff(
            app,
            after.as_bytes(),
            seats.as_bytes(),
            before.as_bytes(),
            &pins,
            ProviderEvidence {
                map,
                map_sha256: "6b56302237ef25c4c91f493e64a79b5e52efed107f7f496ab3a21449563ef641",
                before: prior.as_bytes(),
                before_sha256: "fe1461fc7726ac63fcccbe4d5cf990d2ec8a2318ef4ce6e23b901e0e4b9b417b",
                after: post.as_bytes(),
                after_sha256: "6abd5121ec9467147be25814e4f5d2969d60f1d9b9055866383644bec38ba64a",
            },
        )
        .unwrap();
    assert!(result.exact_match());
}

#[test]
fn joint_directory_receipt_replays_with_an_independently_encoded_stale_grant() {
    use seatwise::apps::verification::{GroupOverlap, Replay};

    let (work, before, app) = directory_fixture();
    let pin = "e357dd090dcdad61dccd03f23288c9791195f877fb94ddf6a13dcc5b5f01c461";
    let directory = concat!(
        r#"{"kind":"directory_group_observations","version":1,"#,
        r#""snapshot_sha256":"e357dd090dcdad61dccd03f23288c9791195f877fb94ddf6a13dcc5b5f01c461","#,
        r#""as_of":"2026-12-20","application":"custom","workspace":"studio","account":"team42","#,
        r#""owner":"okta","authority_id":"west","complete":true,"bindings":["#,
        r#"{"license":"pro","group_id":"group-pro","dedicated_static":true},"#,
        r#"{"license":"basic","group_id":"group-basic","dedicated_static":true}],"observations":["#,
        r#"{"user_id":"app-1","directory_user_id":"person-1","identity_active":true,"app_assigned":true,"#,
        r#""group_only":true,"direct_groups":["group-basic"],"effective_groups":["group-basic","group-pro"]},"#,
        r#"{"user_id":"app-2","directory_user_id":"person-2","identity_active":true,"app_assigned":true,"#,
        r#""group_only":true,"direct_groups":["group-basic"],"effective_groups":["group-basic"]}]}"#,
    ).as_bytes();
    let date = "2026-12-20".parse().unwrap();
    let snapshot = Snapshot::parse_pinned(before, pin, work, None, date, date).unwrap();
    let (receipt, digest) = snapshot
        .compare_groups(app, directory)
        .unwrap()
        .export()
        .unwrap();
    assert_eq!(
        digest,
        "2b81514e5260886c07b2bb983e6411f5dd3bbcc71de188e80434eceef15caf3c"
    );
    let later = "2027-03-01".parse().unwrap();
    let replay = Replay::parse_pinned(before, pin, work, &receipt, &digest, later).unwrap();
    let original = std::str::from_utf8(app)
        .unwrap()
        .replace("pro,false", "pro,true")
        .replacen("basic,true", "basic,false", 1);
    let upstream = std::str::from_utf8(directory).unwrap().replace(
        r#"["group-basic"],"effective_groups":["group-basic","group-pro"]"#,
        r#"["group-pro"],"effective_groups":["group-pro"]"#,
    );
    // Independent pretty, sorted v2 routing, including both exact pre-change digests.
    let review_pin = "95b693fac943da6600f213ab257b7b5b8cbabf83402641a7866cf30453a46dd0";
    let overlap = std::str::from_utf8(directory).unwrap().replacen(
        r#""direct_groups":["group-basic"]"#,
        r#""direct_groups":["group-pro","group-basic"]"#,
        1,
    );
    let evidence = || GroupOverlap {
        before_app: original.as_bytes(),
        before_directory: upstream.as_bytes(),
        review_sha256: review_pin,
        overlap_app: app,
        overlap_directory: overlap.as_bytes(),
    };
    // Sorted checkpoint JSON encoded independently, with distinct membership order.
    let overlap_pin = "617150709fbe25fe5210bc087b464a07be3d5877f66d84bc5df33583d94e307f";
    assert_eq!(
        snapshot.check_group_overlap(date, evidence()).unwrap().1,
        overlap_pin
    );
    let with_overlap = replay
        .check_groups_with_overlap(app, directory, evidence(), overlap_pin)
        .unwrap();
    assert_eq!(with_overlap.needs_review, 1);
    assert_eq!(with_overlap.applications["custom"].selected.differs, 1);
    let summary = replay
        .check_groups_with_review(
            app,
            directory,
            original.as_bytes(),
            upstream.as_bytes(),
            review_pin,
        )
        .unwrap();
    assert_eq!(summary.needs_review, 1);
    assert_eq!(summary.applications["custom"].selected.differs, 1);
    assert_eq!(
        summary.applications["custom"]
            .unselected
            .as_ref()
            .unwrap()
            .matched,
        1
    );
}

#[test]
fn mixed_grants_v1_keeps_directory_and_application_subjects_distinct() {
    use seatwise::apps::{
        ConnectorComparison,
        collector::Scope,
        grants::Grants,
        portfolio::{CheckBlocker, Schedule, Workspace},
    };

    // Independently encoded with length-prefixed UTF-8 fields and compact
    // grant tuples. The protected user's grant binds subject-1, not app-11.
    let pin = "11ec6856e309a8c2af59f95f90c2b386a9dd1bf4c2951cf2a3bc88815771d72e";
    let day = "2026-01-31".parse().unwrap();
    let profile = "version=1\napplication='custom'\nworkspace='studio'\naccount='team42'\n\
        csv='people.csv'\nas_of='2026-01-31'\n\
        grants={assignments='roles.csv',memberships='users.csv',group_links='links.csv',flat={bound='flat.csv'}}\n\
        [policy]\nowner='hybrid'\ncoverage_days=180\nlicenses.pro.inactive='keep'";
    let people = "account,user_id,email,license,assigned_on,protected,authority_id,directory_user_id,last_active\n\
        team42,app-11,lea@example.com,pro,2025-03-01,true,west,subject-1,\n\
        team42,app-20,ira@example.com,pro,2025-04-01,false,,,2026-01-15\n";
    let roles = "as_of,authority_id,grant_id,owner,kind,application,workspace,license\n\
        2026-01-31,west,design,okta,group,custom,studio,pro\n\
        2026-01-31,west,parent,okta,group,gong,sales,paid\n";
    let users = "as_of,authority_id,grant_id,user_id,email,inherited\n\
        2026-01-31,west,design,subject-1,lea@example.com,false\n\
        2026-01-31,west,leaf,subject-3,jo@example.com,false\n\
        2026-01-31,west,parent,subject-3,jo@example.com,true\n";
    let links = "as_of,authority_id,child_group_id,parent_group_id\n\
        2026-01-31,west,leaf,parent\n";
    let flat = "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        2026-01-31,custom,studio,team42,app-20,ira@example.com,pro,direct,direct,vendor,assignment-2\n";
    let scope = Scope {
        application: "custom",
        workspace: "studio",
        account: Some("team42"),
    };
    let export = Grants::from_directory_with_links(
        roles.as_bytes(),
        users.as_bytes(),
        links.as_bytes(),
        "custom",
        "studio",
        day,
    )
    .unwrap()
    .with_bound_flat_grants(flat.as_bytes())
    .unwrap();
    let summary = export.preflight(scope, 2).unwrap();
    assert_eq!(
        (
            summary.authorities,
            summary.subscriptions,
            summary.assignments
        ),
        (2, 2, 2)
    );
    assert!(summary.blocked.is_empty());
    assert!(
        export
            .preflight(
                Scope {
                    account: None,
                    ..scope
                },
                2
            )
            .is_err()
    );
    assert!(
        export
            .preflight(
                Scope {
                    workspace: "other",
                    ..scope
                },
                2
            )
            .is_err()
    );
    assert!(export.preflight(scope, 1).is_err());
    let files = [
        ("seatwise.d/team.toml", profile),
        ("people.csv", people),
        ("roles.csv", roles),
        ("users.csv", users),
        ("links.csv", links),
        ("flat.csv", flat),
    ];
    let host = Workspace::from_files(files.map(|(name, csv)| (name, csv.as_bytes()))).unwrap();
    let inputs = host.grant_inputs("team").unwrap();
    assert_eq!(
        inputs.iter().map(|i| i.key).collect::<Vec<_>>(),
        ["assignments", "memberships", "group-links", "bound-flat"]
    );
    let schedule = Schedule::default();
    host.run_schedule_with_ownership_pin(day, schedule, pin)
        .unwrap();
    let dated = format!("grant_inbox='directory'\n{profile}");
    let dated_files = [
        ("seatwise.d/team.toml", dated.as_str()),
        ("people.csv", people),
        ("directory/2026-01-31/roles.csv", roles),
        ("directory/2026-01-31/users.csv", users),
        ("directory/2026-01-31/links.csv", links),
        ("directory/2026-01-31/flat.csv", flat),
    ];
    let daily =
        Workspace::from_files(dated_files.map(|(name, csv)| (name, csv.as_bytes()))).unwrap();
    daily
        .run_schedule_with_ownership_pin(day, schedule, pin)
        .unwrap();
    assert!(daily.ownership(day).unwrap().mapped_reconciled());
    for i in 2..dated_files.len() {
        let mut missing = dated_files;
        missing[i] = files[i];
        let incomplete =
            Workspace::from_files(missing.map(|(name, csv)| (name, csv.as_bytes()))).unwrap();
        assert!(incomplete.ownership(day).is_err());
        assert!(
            incomplete
                .run_schedule_with_ownership_pin(day, schedule, pin)
                .is_err()
        );
    }
    for (old, new) in [
        ("subject-1", "app-11"),
        ("design", "replacement"),
        ("assignment-2", "assignment-3"),
        ("west", "east"),
    ] {
        let edited = files.map(|(path, text)| (path, text.replace(old, new)));
        let other = Workspace::from_files(edited.iter().map(|(path, csv)| (*path, csv.as_bytes())))
            .unwrap();
        assert!(other.ownership(day).unwrap().mapped_reconciled());
        let check = other
            .check_schedule_with_ownership_pin(day, schedule, Some(pin))
            .unwrap();
        assert_eq!(
            check.scheduled_attention,
            Err(CheckBlocker::GrantContinuity)
        );
        assert!(check.ownership_pin.is_none());
    }
    let reference = BTreeMap::from([
        ("assignments", roles),
        ("memberships", users),
        ("group-links", links),
        ("bound-flat", flat),
    ]);
    let compare = |candidate: &BTreeMap<&str, &str>| {
        host.compare_directory("team", people.as_bytes(), &reference, candidate, day)
    };
    let mut candidate = reference.clone();
    assert!(
        daily
            .compare_directory("team", people.as_bytes(), &reference, &candidate, day)
            .unwrap()
            .matches()
    );
    let reordered = "email,user_id,grant_id,authority_id,as_of,inherited\n\
        JO@example.com,subject-3,parent,west,2026-01-31,true\n\
        LEA@example.com,subject-1,design,west,2026-01-31,false\n\
        jo@example.com,subject-3,leaf,west,2026-01-31,false\n";
    candidate.insert("memberships", reordered);
    assert!(compare(&candidate).unwrap().matches());
    fn bytes<'a>(files: &BTreeMap<&'a str, &str>) -> BTreeMap<&'a str, Vec<u8>> {
        files
            .iter()
            .map(|(&key, data)| (key, data.as_bytes().to_vec()))
            .collect()
    }
    let replay =
        |before: &BTreeMap<&str, &str>, after: &BTreeMap<&str, &str>, pin: Option<&str>| {
            host.replay_connector(
                "team",
                people.as_bytes(),
                seatwise::apps::ConnectorExports::Directory {
                    reference: &bytes(before),
                    candidate: &bytes(after),
                },
                day,
                pin,
            )
        };
    let baseline = replay(&reference, &reference, None).unwrap();
    let frozen = Some(baseline.reference_pin.as_str());
    let checked = replay(&reference, &candidate, frozen).unwrap();
    assert!(checked.reference_checked && checked.comparison.matches());
    assert_ne!(baseline.candidate_sha256, checked.candidate_sha256);
    for key in reference.keys() {
        let mut replacement = reference.clone();
        let changed = format!("{}\n", reference[key]);
        replacement.insert(key, &changed);
        assert!(
            replay(&replacement, &replacement, None)
                .unwrap()
                .comparison
                .matches()
        );
        assert!(
            replay(&replacement, &replacement, frozen)
                .unwrap_err()
                .contains("reference changed")
        );
    }
    let other = roles.replace("gong,sales", "gong,support");
    let check_export = |assignments: &str, memberships: &str| {
        let fresh = Grants::from_directory_with_links(
            assignments.as_bytes(),
            memberships.as_bytes(),
            links.as_bytes(),
            "custom",
            "studio",
            day,
        )
        .unwrap()
        .with_bound_flat_grants(flat.as_bytes())
        .unwrap();
        export.compare_export(&fresh, scope, 2).unwrap()
    };
    assert!(check_export(roles, reordered).passed());
    let drift = check_export(&other, reordered);
    assert_eq!(drift.changed_authorities, 1);
    assert!(drift.reference.blocked.is_empty() && drift.candidate.blocked.is_empty());
    assert!(!drift.passed() && !drift.json().to_string().contains('@'));
    assert!(!check_export(roles, &users.replace("subject-1", "other-id")).passed());
    assert!(!check_export(roles, &users.replace("subject-3", "new-leaf-id")).passed());
    let later = |roles: &str, members: &str, flat: &str| {
        let dated = |csv: &str| csv.replace("2026-01-31", "2026-02-01");
        Grants::from_directory_with_links(
            dated(roles).as_bytes(),
            dated(members).as_bytes(),
            dated(links).as_bytes(),
            "custom",
            "studio",
            "2026-02-01".parse().unwrap(),
        )
        .unwrap()
        .with_bound_flat_grants(dated(flat).as_bytes())
        .unwrap()
    };
    let refresh = later(roles, reordered, flat);
    let history = |next: &Grants| export.compare_later_export(next, scope, 2, 2).unwrap();
    assert!(history(&refresh).passed());
    assert!(Grants::check_consistency([&export, &refresh]).is_err());
    assert!(export.compare_export(&refresh, scope, 2).is_err());
    assert!(export.compare_later_export(&export, scope, 2, 2).is_err());
    assert!(refresh.compare_later_export(&export, scope, 2, 2).is_err());
    let elsewhere = history(&later(&other, users, flat));
    assert!(!elsewhere.passed());
    assert_eq!(elsewhere.changed_authorities, 1);
    assert_eq!(elsewhere.changes.ids_compared, 2);
    assert_eq!(elsewhere.changes.routes, 0);
    let changed = history(&later(
        roles,
        &users.replace("subject-1", "replacement"),
        &flat.replace("vendor,", "vendor2,"),
    ));
    assert_eq!(changed.changes.user_ids, 1);
    assert_eq!(changed.changes.authority_ids, 1);
    assert_eq!(changed.changed_authorities, 3);
    assert!(!changed.json().to_string().contains('@'));
    candidate.insert("assignments", &other);
    let changed = compare(&candidate).unwrap();
    assert!(matches!(
        changed,
        ConnectorComparison::Directory {
            assignments: 2,
            changed_authorities: 1,
            candidate_reconciled: true,
        }
    ));
    assert!(!changed.matches() && !changed.json().to_string().contains('@'));
    let shared = format!("{roles}2026-01-31,west,design,okta,group,gong,sales,paid\n");
    let blocked = history(&later(&shared, users, flat));
    assert_eq!(blocked.changes.routes, 1);
    assert_eq!(blocked.changes.ids_compared, 1);
    assert_eq!(blocked.json()["candidate_blocked"]["shared"], 1);
    candidate.insert("assignments", &shared);
    assert!(matches!(
        compare(&candidate).unwrap(),
        ConnectorComparison::Directory {
            candidate_reconciled: false,
            ..
        }
    ));
    candidate.remove("group-links");
    assert!(compare(&candidate).is_err());
    candidate.insert(
        "group-links",
        "as_of,authority_id,child_group_id,parent_group_id,extra\n",
    );
    assert!(compare(&candidate).is_err());
}

#[test]
fn independent_figma_pin_covers_protected_and_excluded_people_across_deliveries() {
    use seatwise::apps::portfolio::{CheckBlocker, InputStatus, Schedule, SchedulePins, Workspace};

    // Independently encoded from the normalized membership and policy, not a
    // digest generated by Seatwise. Deliberately different tenant and log IDs.
    let pin = "1c627b934cc98b0274e044a4a53717ae5ce29f4287bdbaadf2fa63f7da20192e";
    let day = "2026-01-31".parse().unwrap();
    let policy = "figma_plan='enterprise'\nactivity_org_id='12'\n[policies]\nguest_handling='exclude'\nprotected_groups=['Core']";
    let profile = "version=1\napplication='figma'\nworkspace='design'\naccount='123'\nconfig='policy.toml'\ncsv='people.csv'\nas_of='2026-01-31'\nfigma_directory='directory.csv'\nfigma_activity='activity.json'";
    let people = "name,email,role,date_added,seat_type,paid_seat_date_assigned,scim_provisioned,last_seen_figma\n\
        Casey,casey@example.com,member,2024-06-02,Full,2024-06-02,true,2026-01-01\n\
        Avery,avery@example.com,admin,2023-04-03,Dev,2023-09-03,false,\n\
        Harper,harper@example.net,guest,2025-07-01,View,,false,\n";
    let directory = "as_of,email,figma_user_id,email_verified,department,groups\n\
        2026-01-31,harper@example.net,99,true,,-\n\
        2026-01-31,casey@example.com,42,true,Design,Staff;Core\n\
        2026-01-31,avery@example.com,65,true,Ops,Staff\n";
    let activity = r#"{"version":1,"org_id":"12","from":"2026-01-01","through":"2026-01-31","file_activity":[]}"#;
    let files = [
        ("seatwise.d/first.toml", profile),
        ("policy.toml", policy),
        ("people.csv", people),
        ("directory.csv", directory),
        ("activity.json", activity),
    ];
    fn load<'a>(files: &[(&'a str, &'a str)]) -> Workspace<'a> {
        Workspace::from_files(files.iter().map(|&(path, data)| (path, data.as_bytes()))).unwrap()
    }
    let schedule = Schedule::default();
    let saved = load(&files);
    let capture = saved
        .check_schedule_with_figma_pin(day, schedule, None, None)
        .unwrap();
    assert_eq!(capture.figma_pin.as_deref(), Some(pin));
    let individual = saved
        .check_schedule_with_roster_pin(day, schedule, SchedulePins::default(), "first")
        .unwrap();
    assert_eq!(individual.roster_pin.as_deref(), Some(pin));
    assert!(individual.figma_pin.is_none());
    let mut guarded = files;
    let pinned = format!("scheduled_roster_sha256='{pin}'\n{profile}");
    guarded[0].1 = &pinned;
    assert!(load(&guarded).scheduled(day).is_ok());
    let offer = "[billing]\nmodel='per_assignment'\ncurrency='USD'\nmonthly_price_cents={full=2000,dev=900,collab=300}";
    let comparison = load(&guarded).compare_pricing(day, "first", offer).unwrap();
    assert_eq!(comparison.proposed.totals.excluded, 1);
    assert_eq!(
        comparison.proposed.totals.currencies["USD"].current_monthly_cents,
        2900
    );
    assert!(comparison.difference.is_none());
    let changed = policy.replace("'Core'", "'Design'");
    guarded[1].1 = &changed;
    let drift = load(&guarded);
    assert!(drift.audit(day).is_ok());
    assert!(drift.compare_pricing(day, "first", offer).is_err());
    assert!(
        drift
            .compare_pricing_unchanged(day, "first", offer)
            .is_err()
    );
    let check = drift.check_schedule(day, schedule).unwrap();
    assert_eq!(check.profiles["first"], InputStatus::RosterMismatch);
    assert_eq!(
        check.scheduled_attention,
        Err(CheckBlocker::FigmaContinuity)
    );
    assert!(drift.scheduled(day).is_err());
    let earlier = profile.replace("2026-01-31", "2026-01-30");
    let groups = directory
        .replace("2026-01-31", "2026-01-30")
        .replace("Staff;Core", "core;staff");
    let events = activity
        .replace("2026-01-31", "2026-01-30")
        .replace("[]", r#"[["42","2026-01-29"]]"#);
    let mut reordered = people.lines().collect::<Vec<_>>();
    reordered[1..].reverse();
    let roster = reordered.join("\n").replace("2026-01-01", "2026-01-29");
    let mut refreshed = [
        ("seatwise.d/renamed.toml", earlier.as_str()),
        files[1],
        ("people.csv", &roster),
        ("directory.csv", &groups),
        ("activity.json", &events),
    ];
    let previous = load(&refreshed);
    assert!(
        previous
            .run_schedule_with_figma_pin(day, schedule, pin, None)
            .is_ok()
    );

    let capture = SchedulePins {
        figma: Some(Some(pin)),
        settings: Some(None),
        ..Default::default()
    };
    let settings = saved
        .check_schedule_with_pins(day, schedule, capture)
        .unwrap()
        .settings_pin
        .unwrap();
    let pins = SchedulePins {
        figma: Some(pin),
        settings: Some(settings.as_str()),
        ..Default::default()
    };
    // Only the settings guard cares about the local name, not the new export.
    assert_eq!(
        previous
            .check_schedule_with_pins(day, schedule, pins.expectations())
            .unwrap()
            .scheduled_attention,
        Err(CheckBlocker::Settings)
    );
    refreshed[0].0 = files[0].0;
    load(&refreshed)
        .run_schedule_with_pins(day, schedule, pins)
        .unwrap();
    let edited = format!("{policy}\n# amended");
    refreshed[1].1 = &edited;
    assert!(
        load(&refreshed)
            .run_schedule_with_pins(day, schedule, pins)
            .is_err()
    );

    for (i, replacement) in [
        (0, profile.replace("'123'", "'124'")),
        (0, profile.replace("figma_activity='activity.json'", "")),
        (1, policy.replace("'Core'", "'Design'")),
        (1, format!("{policy}\nprotect_admins=false")),
        (2, people.replace("admin,", "member,")),
        (
            2,
            people
                .replace("Full,", "Dev,")
                .replace("Dev,2023", "Full,2023"),
        ),
        (2, people.replace("2023-04-03", "2023-04-04")),
        (2, people.replace("2023-09-03", "2023-09-04")),
        (2, people.replace("View,,false", "View,,true")),
        (3, directory.replace(",99,", ",101,")),
        (3, directory.replace("Staff;Core", "Staff")),
        (3, directory.replace("Ops", "Design")),
    ] {
        let mut inputs = files;
        inputs[i].1 = &replacement;
        let other = load(&inputs);
        assert!(other.scheduled(day).is_ok());
        let check = other
            .check_schedule_with_pins(day, schedule, capture)
            .unwrap();
        assert_eq!(
            check.scheduled_attention,
            Err(CheckBlocker::FigmaContinuity)
        );
        assert!(check.figma_pin.is_none() && check.settings_pin.is_none());
        assert!(
            other
                .run_schedule_with_figma_pin(day, schedule, pin, None)
                .is_err()
        );
    }
    for (i, replacement) in [
        (0, profile.replace("account='123'", "")),
        (0, profile.replace("'123'", "'tenant'")),
        (2, people.replace("admin,", "unknown,")),
        (2, people.replace("2023-04-03", "2027-04-03")),
        (2, people.replace("2023-09-03", "")),
        (2, people.replace("View,,false", "View,bad,false")),
        (2, people.replace("View,,false", "View,,")),
        (3, directory.replace("Ops,Staff", "Ops,")),
    ] {
        let mut inputs = files;
        inputs[i].1 = &replacement;
        let check = load(&inputs)
            .check_schedule_with_figma_pin(day, schedule, None, None)
            .unwrap();
        assert_eq!(check.profiles["first"], InputStatus::IncompleteFigma);
        assert!(!check.ready() && check.figma_pin.is_none());
    }
}

#[test]
fn native_batch_replay_needs_both_pins_and_a_terminal_event_even_after_all_results() {
    use seatwise::receipts::{State, replay};

    // Independently encoded v1 files. Do not regenerate the pins with the reader.
    let snapshot = br#"{
  "changes": [
    {
      "previous_seat": "Full",
      "record": 3,
      "target_seat": "Dev",
      "user_id": "9653"
    },
    {
      "previous_seat": "Collab",
      "record": 7,
      "target_seat": "View",
      "user_id": "1672"
    }
  ],
  "created_at": "2026-01-31T12:00:00Z",
  "export_date": "2026-01-30",
  "provider": "figma_direct",
  "tenant_id": "1278",
  "version": 1
}"#;
    let original = "5eca253a9bae6516d64438f430181a3d9b8f14357cae01b95e79fd783fe551c2";
    let log = r#"{"at":"2026-01-31T12:00:01Z","event":"approved","provider":"figma_direct","records":[3,7],"snapshot_sha256":"5eca253a9bae6516d64438f430181a3d9b8f14357cae01b95e79fd783fe551c2","version":1}
{"at":"2026-01-31T12:00:02Z","event":"started","record":3}
{"at":"2026-01-31T12:00:03Z","event":"result","record":3,"status":"already_at_target"}
{"at":"2026-01-31T12:00:04Z","event":"started","record":7}
{"at":"2026-01-31T12:00:05Z","event":"result","record":7,"status":"verified"}
{"already_at_target":1,"at":"2026-01-31T12:00:06Z","event":"completed","verified":1}
"#;
    let pin = "8ec24aa2da74a44cf6c1ff589fb20df79ca96d69a24f25ca52cbc024278370cc";
    let today = "2026-04-01".parse().unwrap();
    let summary = replay(snapshot, original, log.as_bytes(), pin, today).unwrap();
    assert_eq!(summary.date, "2026-01-31");
    assert_eq!(summary.provider, "figma_direct");
    assert_eq!(summary.state, State::Completed);
    assert_eq!(summary.stopped_step, None);
    assert_eq!(
        summary.counts,
        BTreeMap::from([("already at target", 1), ("verified", 1)])
    );
    let partial = log
        .split_once("{\"already_at_target\"")
        .unwrap()
        .0
        .as_bytes();
    let short_pin = "e929eff55402560c515e5ad0e1837eadafeaf9bbd7917e09415f12879e497d0c";
    assert!(replay(snapshot, original, partial, pin, today).is_err());
    assert!(replay(snapshot, pin, log.as_bytes(), pin, today).is_err());
    let interrupted = replay(snapshot, original, partial, short_pin, today).unwrap();
    assert_eq!(interrupted.state, State::Interrupted);
    assert_eq!(interrupted.counts, summary.counts);
}

#[test]
fn completed_native_receipt_can_still_have_an_unselected_admin_seat_loss() {
    use seatwise::receipts::{Observations, Population, ReviewedBatch, State};

    // Independently encoded v2 approval and v1 observation manifest. The
    // observation reverses People row order, but not directory row order.
    let snapshot = br#"{"provider":"figma_direct","tenant_id":"444","changes":[{"record":2,"user_id":"777","previous_seat":"Full","target_seat":"Dev"}],"created_at":"2026-01-31T12:00:00Z","export_date":"2026-01-30","version":1}"#;
    let plan = br#"{
  "inputs": {
    "csv_sha256": "6d39dea5501d8d1094d064bd6071edc1fdf21aee1ac80a98d6cc5cd50edffcb4",
    "export_date": "2026-01-30",
    "mapping_version": "2026-01-01.1",
    "policy_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
  },
  "preview": {
    "changes": [
      {
        "confidence": "High",
        "previous_seat": "Full",
        "reason": "Example",
        "record": 2,
        "target_seat": "Dev",
        "user_id": "777"
      }
    ],
    "provider": "figma_direct",
    "tenant_id": "444"
  },
  "version": 1
}"#;
    let log = br#"{"event":"approved","version":2,"provider":"figma_direct","snapshot_sha256":"17064c0c303d4091734947525f17e8c553fa6184dfaebf1de2c8922c586bdda9","plan_sha256":"52d08bfbf01acd8580bd2c959ae69fed836039e89c834a121a6ef3ab29ef3cd5","records":[2],"at":"2026-01-31T12:00:00Z"}
{"event":"started","record":2,"at":"2026-01-31T12:00:00Z"}
{"event":"result","record":2,"status":"verified","at":"2026-01-31T12:00:00Z"}
{"event":"completed","verified":1,"already_at_target":0,"at":"2026-01-31T12:00:00Z"}
"#;
    let batch = ReviewedBatch::parse_pinned(
        snapshot,
        "17064c0c303d4091734947525f17e8c553fa6184dfaebf1de2c8922c586bdda9",
        log,
        "86411b26946de3e964b25dfb3b413432d5d9d5b508a1e5f493721091f81d910c",
        plan,
        "52d08bfbf01acd8580bd2c959ae69fed836039e89c834a121a6ef3ab29ef3cd5",
        "2026-02-01".parse().unwrap(),
    )
    .unwrap();
    assert_eq!(batch.summary().state, State::Completed);
    let files = Observations {
        manifest: br#"{"version":1,"figma_tenant_id":"444","receipt_sha256":"86411b26946de3e964b25dfb3b413432d5d9d5b508a1e5f493721091f81d910c","observed_at":"2026-01-31T12:00:01Z","before_count":2,"after_count":2,"before_directory_sha256":"1f150572018c4202f4f3ffb4cbbac4b74c4bc9f502de7f981dffd06aa936b86f","after_sha256":"fefa96f70e91ea8f6d45b3f8c055cb0faf6842e2c55b202b01f240fc9f09194d","after_directory_sha256":"006a172b45375f18dbf6237551264529de1816b1256038e891bdc1cfdeb6e0c5"}"#,
        manifest_sha256: "ae019fdfb072ce513e4fdb4d3d41c4c27dc3a4fdbc8e2ec87936017df9c40bc3",
        before: b"name,email,role,date_added,seat_type,paid_seat_date_assigned,scim_provisioned\n\
            A,a@example.com,member,2024-01-01,Full,2024-01-01,true\n\
            B,b@example.com,admin,2024-01-01,Dev,2024-01-01,false\n",
        before_directory: b"as_of,email,figma_user_id,email_verified,department,groups\n\
            2026-01-30,a@example.com,777,true,,-\n2026-01-30,b@example.com,778,true,,-\n",
        after: b"name,email,role,date_added,seat_type,paid_seat_date_assigned,scim_provisioned\n\
            B,b@example.com,admin,2024-01-01,View,2024-01-01,false\n\
            A,a@example.com,member,2024-01-01,Dev,2024-01-01,true\n",
        after_directory: b"as_of,email,figma_user_id,email_verified,department,groups\n\
            2026-01-31,a@example.com,777,true,,-\n2026-01-31,b@example.com,778,true,,-\n",
    };
    let instant = "2026-01-31T12:00:01Z";
    let now = instant.parse().unwrap();
    let result = batch.compare(files, now).unwrap();
    assert_eq!(result.selected.matched, 1);
    assert_eq!(result.unselected.differs, 1);
    assert!(result.needs_review());
    assert!(
        batch
            .compare(files, "2026-01-31T12:00:00Z".parse().unwrap())
            .is_err()
    );
    let before = Population {
        people: files.before,
        directory: files.before_directory,
        count: 2,
    };
    let after = Population {
        people: files.after,
        directory: files.after_directory,
        count: 2,
    };
    assert!(
        batch
            .capture_observations(before, after, "445", instant, now)
            .is_err()
    );
    assert!(
        batch
            .capture_observations(
                before,
                Population { count: 1, ..after },
                "444",
                instant,
                now
            )
            .is_err()
    );
    let capture = batch
        .capture_observations(before, after, "444", instant, now)
        .unwrap();
    assert!(capture.summary.needs_review());
    let saved = Observations {
        manifest: &capture.manifest,
        manifest_sha256: &capture.manifest_sha256,
        ..files
    };
    assert_eq!(batch.compare(saved, now).unwrap().unselected.differs, 1);
    assert!(
        batch
            .compare(
                Observations {
                    manifest: files.manifest,
                    ..saved
                },
                now
            )
            .is_err()
    );
}

#[test]
fn entra_replay_checks_the_app_role_even_when_the_group_and_figma_seat_match() {
    use seatwise::receipts::{Observations, ReviewedBatch};

    // Independent v2 approval and v1 collector evidence for one Full to View move.
    let snapshot = br#"{"provider":"entra","tenant_id":"11111111-0000-4000-8000-000000000000","service_principal_id":"22222222-0000-4000-8000-000000000000","figma_tenant_id":"44","changes":[{"record":2,"figma_user_id":"52","assignment":{"entra_user_id":"33333333-0000-4000-8000-000000000000","source":{"seat":"Full","group_id":"44444444-0000-4000-8000-000000000000","role_id":"55555555-0000-4000-8000-000000000000"},"destination":{"seat":"View","group_id":"66666666-0000-4000-8000-000000000000","role_id":"77777777-0000-4000-8000-000000000000"}}}],"created_at":"2026-01-31T12:00:00Z","export_date":"2026-01-30","version":1}"#;
    let plan = br#"{
  "inputs": {
    "csv_sha256": "26e23ead7570bb792ac1e3b7e1d4b701d07f2419949d3590e254d53ba3836321",
    "export_date": "2026-01-30",
    "mapping_version": "2026-01-01.1",
    "policy_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
  },
  "preview": {
    "changes": [
      {
        "assignment": {
          "destination": {
            "group_id": "66666666-0000-4000-8000-000000000000",
            "role_id": "77777777-0000-4000-8000-000000000000",
            "seat": "View"
          },
          "entra_user_id": "33333333-0000-4000-8000-000000000000",
          "source": {
            "group_id": "44444444-0000-4000-8000-000000000000",
            "role_id": "55555555-0000-4000-8000-000000000000",
            "seat": "Full"
          }
        },
        "confidence": "High",
        "figma_user_id": "52",
        "reason": "Example",
        "record": 2
      }
    ],
    "figma_tenant_id": "44",
    "provider": "entra",
    "service_principal_id": "22222222-0000-4000-8000-000000000000",
    "tenant_id": "11111111-0000-4000-8000-000000000000"
  },
  "version": 1
}"#;
    let log = br#"{"event":"approved","at":"2026-01-31T12:00:00Z","provider":"entra","version":2,"records":[2],"plan_sha256":"2e5eb04cda4a20b89d449062c69b3e75c1c7eb8b3a13827263b87d87878f5eec","snapshot_sha256":"ec37586e001fcaf1ea85be2e986679c4ec7dd8750049f4e6bff4845d1c992178"}
{"event":"started","at":"2026-01-31T12:00:00Z","record":2}
{"event":"result","at":"2026-01-31T12:00:00Z","record":2,"status":"verified"}
{"event":"completed","at":"2026-01-31T12:00:00Z","verified":1,"already_at_target":0}
"#;
    let batch = ReviewedBatch::parse_pinned(
        snapshot,
        "ec37586e001fcaf1ea85be2e986679c4ec7dd8750049f4e6bff4845d1c992178",
        log,
        "455463678dbe4d18843860455c653dc295bcd2c2975d3be0f02a0a0dd5440aa0",
        plan,
        "2e5eb04cda4a20b89d449062c69b3e75c1c7eb8b3a13827263b87d87878f5eec",
        "2026-01-31".parse().unwrap(),
    )
    .unwrap();
    let before = "name,email,role,date_added,seat_type,paid_seat_date_assigned,scim_provisioned\nA,a@example.com,member,2024-01-01,Full,2024-01-01,true\n";
    let ids = "as_of,email,figma_user_id,email_verified,department,groups\n2026-01-30,a@example.com,52,true,,-\n";
    let after = before.replace("Full", "View");
    let directory = ids.replace("2026-01-30", "2026-01-31");
    let files = Observations {
        manifest: br#"{"version":1,"figma_tenant_id":"44","receipt_sha256":"455463678dbe4d18843860455c653dc295bcd2c2975d3be0f02a0a0dd5440aa0","observed_at":"2026-01-31T14:00:00Z","before_count":1,"after_count":1,"before_directory_sha256":"1be8e38261544927f884b7776ec427905caadbe0fbe966dd0aa142555b8ad738","after_sha256":"b33bce74905f7ea19fbc280298a833be43f0b1ce195ff70dd5324f0445b7b417","after_directory_sha256":"ea65a1428807fefcd1b19bb873b6d0f8ed9e45b447f3fa1ed33b3ba8e29390db"}"#,
        manifest_sha256: "03acdc47074a891302a106fee307c68aaad1222277f53233acb8571fecb43af0",
        before: before.as_bytes(),
        before_directory: ids.as_bytes(),
        after: after.as_bytes(),
        after_directory: directory.as_bytes(),
    };
    let idp = r#"{"version":1,"provider":"entra","directory":"11111111-0000-4000-8000-000000000000","application_id":"22222222-0000-4000-8000-000000000000","figma_tenant_id":"44","receipt_sha256":"455463678dbe4d18843860455c653dc295bcd2c2975d3be0f02a0a0dd5440aa0","observations_sha256":"03acdc47074a891302a106fee307c68aaad1222277f53233acb8571fecb43af0","observed_at":"2026-01-31T14:00:00Z","subjects":[{"figma_user_id":"52","directory_user_id":"33333333-0000-4000-8000-000000000000","account_active":true,"app_active":true,"dedicated":true,"group_ids":["66666666-0000-4000-8000-000000000000"],"grants":[{"seat":"View","group_id":"66666666-0000-4000-8000-000000000000","role_id":"77777777-0000-4000-8000-000000000000"}]}]}"#;
    let pin = "8a55c877c0bd5efafa011588e7fc0baac771a8ba3d72b0b08c866f636e696977";
    let now = "2026-01-31T14:00:00Z".parse().unwrap();
    let case = "entra:Full:View".parse().unwrap();
    let policy = seatwise::receipts::PolicyInputs {
        config: "",
        people: files.before,
        directory: None,
        activity: None,
    };
    let missing = batch
        .check_pilot(case, policy, files, None, now)
        .unwrap_err();
    assert!(missing.contains("require independent IdP observations"));
    // This frozen plan predates the current mapping. A matching role and
    // observed seat alone cannot reproduce its original audit.
    let old = batch
        .check_pilot(case, policy, files, Some((idp.as_bytes(), pin)), now)
        .unwrap_err();
    assert!(old.contains("original product mapping"));
    let exact = batch
        .compare_with_idp(files, idp.as_bytes(), pin, now)
        .unwrap();
    assert!(!exact.needs_review());
    assert_eq!(exact.idp.unwrap().selected.matched, 1);
    let changed = idp.replace("77777777-", "55555555-");
    assert!(
        batch
            .compare_with_idp(files, changed.as_bytes(), pin, now)
            .is_err()
    );
    let conflict = batch
        .compare_with_idp(
            files,
            changed.as_bytes(),
            "9d56fb26e5cce1493c46759a2ac3d5674bf9a0945c79123755e3bd23e3e53cf3",
            now,
        )
        .unwrap();
    assert!(conflict.needs_review());
    assert_eq!(conflict.selected.matched, 1);
    assert_eq!(conflict.idp.unwrap().selected.differs, 1);
}

// Original signals-v1 import from 1763e40. Keep the stored join independent
// of the current importer, including the unknown premium activity on record 3.
const JOINED: &[u8] = b"email,license,assigned_on,protected,account,user_id,seatwise_collector,seatwise_app,seatwise_workspace,seatwise_as_of,seatwise_period,last_use,last_login,last_export\n\
    kit@example.com,pro,2025-02-12,false,demo-team,app-7,signals-v1,custom,workshop,2026-01-31,120,2026-01-25,2026-01-22,2025-10-15\n\
    ren@example.com,pro,2025-02-10,false,demo-team,app-2,signals-v1,custom,workshop,2026-01-31,120,2025-10-18,2025-10-16,\n\
    tay@example.com,pro,2025-03-05,true,demo-team,app-9,signals-v1,custom,workshop,2026-01-31,120,2025-10-12,2025-10-10,2025-10-09\n\
    sol@example.com,pro,2025-05-08,false,demo-team,app-3,signals-v1,custom,workshop,2026-01-31,120,2026-01-20,2026-01-20,2026-01-19\n";

#[test]
fn isolated_collector_checks_the_frozen_workshop_exchange_without_a_roster() {
    use seatwise::apps::collector::Exchange;
    use seatwise::apps::portfolio::Workspace;

    // Independently encoded from the workshop instructions, including LF.
    let pin = "76d1ff545db6ac5315c5a123bead644b3011c9a3165f32cc224d58c5bb7f2ee7";
    let template = format!(
        "format,application,workspace,account,as_of,period,user_id,email,license,spec_sha256,last_use,last_login,last_export\n\
        signals-v2,custom,workshop,demo-team,2026-01-31,120,app-7,kit@example.com,pro,{pin},,,\n\
        signals-v2,custom,workshop,demo-team,2026-01-31,120,app-2,ren@example.com,pro,{pin},,,\n\
        signals-v2,custom,workshop,demo-team,2026-01-31,120,app-9,tay@example.com,pro,{pin},,,\n\
        signals-v2,custom,workshop,demo-team,2026-01-31,120,app-3,sol@example.com,pro,{pin},,,\n"
    );
    let (spec, _) = Workspace::from_files([(
        "seatwise.d/workshop.toml",
        include_bytes!("../examples/connector.toml").as_slice(),
    )])
    .unwrap()
    .collector_spec("workshop")
    .unwrap();
    let exchange = Exchange {
        spec: &spec,
        spec_sha256: pin,
        template: template.as_bytes(),
        template_sha256: "888490ba0c8bd5329938673fbdf49e54d12b9d5ad35359e5f02702b9fc6d5383",
    };
    let report = include_str!("../examples/connector.signals-v2.csv");
    let day = "2026-01-31".parse().unwrap();
    let request = exchange.request(day, 120).unwrap();
    let scope = request.scope();
    assert_eq!(
        (
            scope.application,
            scope.workspace,
            scope.account,
            request.plan()
        ),
        ("custom", "workshop", Some("demo-team"), "unknown")
    );
    let built = request
        .respond(|field| {
            let dates = match (field.user_id, field.email, field.license) {
                ("app-2", "ren@example.com", "pro") => ["2025-10-18", "2025-10-16", ""],
                ("app-7", "kit@example.com", "pro") => ["2026-01-25", "2026-01-22", "2025-10-15"],
                ("app-9", "tay@example.com", "pro") => ["2025-10-12", "2025-10-10", "2025-10-09"],
                ("app-3", "sol@example.com", "pro") => ["2026-01-20", "2026-01-20", "2026-01-19"],
                _ => return Err("unknown assignment"),
            };
            let date = match field.column {
                "last_use" => dates[0],
                "last_login" => dates[1],
                "last_export" => dates[2],
                _ => return Err("unknown date"),
            };
            Ok((!date.is_empty()).then(|| date.parse().unwrap()))
        })
        .unwrap();
    let sorted = |csv: &str| {
        let mut lines: Vec<_> = csv.lines().map(str::to_owned).collect();
        lines.sort();
        lines
    };
    assert_eq!(sorted(std::str::from_utf8(&built).unwrap()), sorted(report));
    let result = exchange.check(report.as_bytes(), day, 120).unwrap();
    assert_eq!(
        (
            result.assignments,
            result.dated_fields,
            result.unknown_fields
        ),
        (4, 11, 1)
    );
    for wrong in [
        report.replace("app-9", "app-8"),
        report.replace("tay@", "kit@"),
        report.replace("2025-10-09", "2026-02-01"),
        report.replace("app-9,tay", "app-2,ren"),
        report
            .lines()
            .filter(|line| !line.contains("app-9"))
            .collect::<Vec<_>>()
            .join("\n"),
    ] {
        assert!(exchange.check(wrong.as_bytes(), day, 120).is_err());
    }
}

#[test]
fn independently_encoded_tier_mapping_binds_every_workshop_assignment() {
    use seatwise::apps::{SourceKind, portfolio::Workspace};

    // SHA-256 of an independently encoded private collector_spec v1, not
    // generated by the template or import being checked.
    let pin = "76d1ff545db6ac5315c5a123bead644b3011c9a3165f32cc224d58c5bb7f2ee7";
    let profile = include_str!("../examples/connector.toml");
    let day = "2026-01-31".parse().unwrap();
    let settings =
        Workspace::from_files([("seatwise.d/workshop.toml", profile.as_bytes())]).unwrap();
    assert_eq!(settings.collector_spec("workshop").unwrap().1, pin);
    let report = include_str!("../examples/connector.signals-v2.csv");
    let joined = settings
        .import_report(
            "workshop",
            SourceKind::BoundCollector,
            include_bytes!("../examples/connector.roster.csv"),
            report.as_bytes(),
            day,
            120,
        )
        .unwrap();
    let expected = std::str::from_utf8(JOINED)
        .unwrap()
        .replace("signals-v1", &format!("signals-v2:{pin}"));
    assert_eq!(joined, expected.as_bytes());
    let audit = |settings: &str, inventory: &[u8]| {
        Workspace::from_files([
            ("seatwise.d/workshop.toml", settings.as_bytes()),
            ("joined.csv", inventory),
            (
                "examples/connector.grants.csv",
                include_bytes!("../examples/connector.grants.csv").as_slice(),
            ),
        ])
        .unwrap()
        .scheduled(day)
    };
    assert!(audit(profile, &joined).is_ok());
    let pinned = profile.replace(
        "[policy]",
        &format!("[policy]\ncollector_spec_sha256='{pin}'"),
    );
    assert!(audit(&pinned, &joined).is_ok());
    assert!(audit(&pinned, JOINED).is_err());
    let changed = pinned.replace("demo-team", "another-account");
    assert!(Workspace::from_files([("seatwise.d/workshop.toml", changed.as_bytes())]).is_err());
    assert!(
        audit(
            &profile.replace(
                "premium_activity = \"last_export\"",
                "bundled_activity = ['last_export']"
            ),
            &joined
        )
        .is_err()
    );
}

#[test]
fn salesforce_saved_evidence_rechecks_license_mapping_and_pins_the_reader_host() {
    use seatwise::apps::{ConnectorExports, portfolio::Workspace};
    let settings = "version=1\napplication='salesforce'\nworkspace='desk'\naccount='00D000000000001EAA'\n\
        salesforce_domain='example-crm'\nas_of='2026-01-31'\ncsv='crm.csv'\n[policy]\nplan='enterprise'\n\
        coverage_days=90\nsignals=['last_login','last_active']\nlicenses.salesforce.inactive='review'";
    let fields =
        "account,user_id,salesforce_license_id,email,license,protected,assigned_on,last_active";
    let first = "00D000000000001EAA,005000000000001AAA,100000000000001AAA,lee@example.com,salesforce,false,2025-01-01,2025-03-10";
    let second = "00D000000000001EAA,00500000000000BAAQ,100000000000001AAA,jo@example.com,salesforce,true,2025-01-01,2026-01-29";
    let roster = format!("{fields}\n{first}\n{second}\n");
    let saved = format!(
        "{fields},seatwise_app,seatwise_as_of,last_login\n\
        {first},salesforce,2026-01-31,2025-03-01\n{second},salesforce,2026-01-31,\n"
    );
    fn workspace<'a>(profile: &'a str, csv: &'a str) -> Workspace<'a> {
        Workspace::from_files([
            ("seatwise.d/crm.toml", profile.as_bytes()),
            ("crm.csv", csv.as_bytes()),
        ])
        .unwrap()
    }
    let day = "2026-01-31".parse().unwrap();
    let host = workspace(settings, &saved);
    assert_eq!(
        host.collection_plan().unwrap().profiles["crm"].api_signal,
        Some("last_login")
    );
    let report = host.audit(day).unwrap();
    assert_eq!(report.totals.changes, 0);
    let compare = |w: &Workspace, pin: Option<&str>| {
        w.replay_connector(
            "crm",
            roster.as_bytes(),
            ConnectorExports::Files {
                format: "api",
                period: None,
                licenses: None,
                reference: saved.as_bytes(),
                candidate: saved.as_bytes(),
            },
            day,
            pin,
        )
    };
    let original = compare(&host, None).unwrap();
    assert!(original.comparison.matches());
    let other_domain = settings.replace("example-crm", "another");
    let changed = workspace(&other_domain, &saved);
    assert!(compare(&changed, Some(&original.reference_pin)).is_err());
    let cleared = settings.replace("salesforce_domain='example-crm'\n", "");
    let offline = workspace(&cleared, &saved);
    assert!(
        offline.collection_plan().unwrap().profiles["crm"]
            .api_signal
            .is_none()
    );
    assert!(compare(&offline, Some(&original.reference_pin)).is_err());
    let users = b"Id,Email,IsActive,HasUserVerifiedEmail,Profile.UserLicenseId,Profile.UserLicense.Status,LastLoginDate\n\
        00500000000000BAAQ,jo@example.com,true,true,100000000000001AAA,Active,\n\
        005000000000001AAA,lee@example.com,true,true,100000000000001AAA,Active,2025-03-01T01:00:00Z\n";
    let replay = |candidate: &str| {
        offline.compare_native_to_reader(
            "crm",
            roster.as_bytes(),
            users,
            candidate.as_bytes(),
            day,
            90,
        )
    };
    assert!(replay(&saved).unwrap().matches());
    let drift = saved.replace("2026-01-31,\n", "2026-01-31,2026-01-30\n");
    assert_eq!(replay(&drift).unwrap().json()["changed_assignments"], 1);
    assert!(replay(&saved.replace("2025-03-10", "2025-03-11")).is_err());
    for bad in [
        saved.replace("salesforce_license_id", "another"),
        saved.replacen("100000000000001AAA", "100000000000002AAA", 1),
        saved.replacen("100000000000001AAA", "100000000000001AAA ", 1),
        saved.replace("00500000000000BAAQ", "005000000000001AAA"),
    ] {
        assert!(workspace(settings, &bad).audit(day).is_err());
    }
    assert!(
        workspace(&settings.replace("review", "unassign"), &saved)
            .audit(day)
            .is_err()
    );
}

#[test]
fn saved_reader_comparison_binds_both_exports_to_the_original_assignments() {
    use seatwise::apps::{ConnectorComparison, portfolio::Workspace};
    let profile = "version=1\napplication='miro'\nworkspace='boards'\naccount='42'\n\
        inbox='not-opened'\n[policy]\nplan='enterprise-flp'\ncoverage_days=90\n\
        signals=['last_miro_activity','last_active']";
    let fields = "account,user_id,email,license,assigned_on,protected,last_active";
    let first = "42,111,jo@example.com,full,2025-01-01,true,2025-12-20";
    let second = "42,222,lee@example.com,full,2025-06-01,false,";
    let roster = format!("{fields}\n{first}\n{second}\n");
    let header = format!("{fields},seatwise_app,seatwise_as_of,last_miro_activity");
    let jo = format!("{first},miro,2026-01-31,2026-01-30");
    let lee = format!("{second},miro,2026-01-31,");
    let reference = format!("{header}\n{jo}\n{lee}\n");
    let compare = |settings: &str, trusted: &str, candidate: &str| {
        Workspace::from_files([("seatwise.d/art.toml", settings.as_bytes())])
            .unwrap()
            .compare_reader(
                "art",
                roster.as_bytes(),
                trusted.as_bytes(),
                candidate.as_bytes(),
                "2026-01-31".parse().unwrap(),
            )
    };
    let reordered = format!("{header}\r\n{lee}\r\n{jo}\r\n").replace(",111,", ",\"111\",");
    assert!(compare(profile, &reference, &reordered).unwrap().matches());
    for (candidate, count) in [
        (reordered.replace("2026-01-30", "2026-01-27"), 1),
        (reordered.replace(",false,", ",true,"), 1),
        (format!("{header}\n{jo}\n{lee}2026-01-15\n"), 1),
        (
            format!("{header}\n{jo}\n{lee}2026-01-15\n")
                .replace(",false,", ",true,")
                .replace("2026-01-30", ""),
            2,
        ),
    ] {
        assert!(matches!(
            compare(profile, &reference, &candidate).unwrap(),
            ConnectorComparison::Report { format: "api", assignments: 2, changed_assignments }
                if changed_assignments == count
        ));
    }
    for invalid in [
        reference.replace(",true,", ",false,"),
        reference.replace("2025-12-20", "2025-11-20"),
        reference.replace("jo@", "other@"),
        reference.replace("111", "333"),
        reference.replace("42,", "43,"),
        reference.replace("full", "free"),
        reference.replace("2025-06-01", "2025-06-02"),
        reference.replace(",miro,", ",other,"),
        reference.replace("2026-01-31", "2026-02-01"),
        reference.replace("2026-01-30", "2026-02-01"),
        reference.replace("2026-01-30", "unknown"),
        reference.replace("last_miro_activity", "last_login"),
        format!("{header}\n{jo}\n"),
        format!("{header}\n{jo}\n{jo}\n"),
        format!("{reference}{lee}\n"),
    ] {
        assert!(compare(profile, &invalid, &invalid).is_err());
        assert!(compare(profile, &invalid, &reference).is_err());
        assert!(compare(profile, &reference, &invalid).is_err());
    }
    let (_, pin) = Workspace::from_files([("seatwise.d/art.toml", profile.as_bytes())])
        .unwrap()
        .collector_spec("art")
        .unwrap();
    for settings in [
        profile.replace("enterprise-flp", "free"),
        format!("{profile}\nowner='hybrid'"),
        format!("{profile}\ncollector_spec_sha256='{pin}'"),
    ] {
        assert!(compare(&settings, &reference, &reference).is_err());
    }
}

#[test]
fn reader_coverage_separates_missing_dates_from_protection_differences() {
    use seatwise::apps::{ConnectorExports, ReaderCoverage, portfolio::Workspace};

    let profile = b"version=1\napplication='miro'\nworkspace='boards'\naccount='42'\n\
        [policy]\nplan='enterprise-flp'\ncoverage_days=90\nsignals=['last_miro_activity','last_active']";
    let host = Workspace::from_files([("seatwise.d/art.toml", profile.as_slice())]).unwrap();
    let fields = "account,user_id,email,license,assigned_on,protected,last_active";
    let mut roster = format!("{fields}\n");
    let mut reference = format!("{fields},seatwise_app,seatwise_as_of,last_miro_activity\n");
    let mut candidate = reference.clone();
    for (id, left, right, added) in [
        (101, "2026-01-30", "2026-01-30", true),
        (102, "2026-01-30", "2026-01-28", true),
        (103, "2026-01-30", "", false),
        (104, "", "2026-01-30", false),
        (105, "", "", false),
    ] {
        let seat = format!("42,{id},test{id}@example.com,full,2025-01-01");
        roster.push_str(&format!("{seat},false,\n"));
        reference.push_str(&format!("{seat},false,,miro,2026-01-31,{left}\n"));
        candidate.push_str(&format!("{seat},{added},,miro,2026-01-31,{right}\n"));
    }
    let (replay, coverage) = host
        .replay_connector_with_coverage(
            "art",
            roster.as_bytes(),
            ConnectorExports::Files {
                format: "api",
                period: None,
                licenses: None,
                reference: reference.as_bytes(),
                candidate: candidate.as_bytes(),
            },
            "2026-01-31".parse().unwrap(),
            None,
        )
        .unwrap();
    assert_eq!(
        coverage,
        Some(ReaderCoverage {
            same_date: 1,
            different_dates: 1,
            reference_only: 1,
            candidate_only: 1,
            both_unknown: 1,
            protection_changes: 2,
        })
    );
    assert_eq!(replay.json()["changed_assignments"], 4);
    assert!(!replay.comparison.matches());
}

#[test]
fn native_to_reader_requires_verified_copilot_logins_and_current_assignments() {
    use seatwise::apps::{
        ConnectorComparison, NativeReport, Source, SourceKind, portfolio::Workspace,
    };
    let profile = b"version=1\napplication='github-copilot'\nworkspace='dev'\naccount='example'\n\
        inbox='not-opened'\n[policy]\nplan='business'\ncoverage_days=90\n\
        signals=['last_copilot_activity','last_active']";
    let host = Workspace::from_files([("seatwise.d/dev.toml", profile.as_slice())]).unwrap();
    let sources = host.sources("dev").unwrap();
    let reference = Source::reader_reference(&sources).unwrap();
    assert_eq!(
        reference.kind,
        SourceKind::Native(NativeReport::GithubCopilot)
    );
    let fields = "account,user_id,github_login,pending_cancellation,email,license,assigned_on,protected,last_active";
    let first = "example,101,sample-jo,false,jo@example.com,copilot,2025-01-01,true,";
    let second = "example,102,sample-lee,false,lee@example.com,copilot,2026-01-03,false,2026-01-20";
    let roster = format!("{fields}\n{first}\n{second}\n");
    let report = "report_time,login,last_authenticated_at,last_activity_at,last_surface_used\n\
        2026-01-31T10:00:00Z,sample-lee,,2026-01-02T09:00:00Z,IDE\n\
        2026-01-31T10:00:00Z,SAMPLE-JO,,2026-01-30T00:00:00Z,IDE\n";
    let saved = format!(
        "{fields},seatwise_app,seatwise_as_of,last_copilot_activity\n\
        {second},github-copilot,2026-01-31,\n{first},github-copilot,2026-01-31,2026-01-30\n"
    );
    let compare = |input: &str, native: &str, reader: &str| {
        host.compare_native_to_reader(
            "dev",
            input.as_bytes(),
            native.as_bytes(),
            reader.as_bytes(),
            "2026-01-31".parse().unwrap(),
            90,
        )
    };
    assert!(compare(&roster, report, &saved).unwrap().matches());
    let drift = saved
        .replace("2026-01-30", "")
        .replace("01-03,false", "01-03,true");
    assert!(matches!(
        compare(&roster, report, &drift).unwrap(),
        ConnectorComparison::Report {
            format: "native-to-api",
            assignments: 2,
            changed_assignments: 2
        }
    ));
    for flag in ["true", ""] {
        let change = |s: &str| s.replace("sample-lee,false", &format!("sample-lee,{flag}"));
        assert!(compare(&change(&roster), report, &change(&saved)).is_err());
    }
    assert!(compare(&roster, &report.replace("SAMPLE-JO", "other"), &saved).is_err());
    assert!(compare(&roster, report, &saved.replace("sample-jo", "other")).is_err());
    assert!(compare(&roster, report, &saved.replace("2026-01-20", "")).is_err());
    assert!(compare(&roster, &saved, &saved).is_err());
}

#[test]
fn reader_activity_is_shared_across_tiers_but_local_protections_are_not() {
    use seatwise::apps::portfolio::Workspace;
    let profile =
        b"version=1\napplication='google-workspace'\nworkspace='office'\naccount='C123'\n\
        [policy]\nplan='business-standard'\nsignals=['last_login','last_active']";
    let host = Workspace::from_files([("seatwise.d/office.toml", profile.as_slice())]).unwrap();
    assert!(seatwise::apps::Source::reader_reference(&host.sources("office").unwrap()).is_none());
    let fields = "user_id,email,account,license,protected,assigned_on,last_active";
    let first = "u1,lee@example.com,C123,base,false,2025-01-01,";
    let second = "u1,lee@example.com,C123,extra,false,2025-02-01,";
    let roster = format!("{fields}\n{first}\n{second}\n");
    let suffix = ",google-workspace,2026-01-31,2026-01-28";
    let saved = format!(
        "{fields},seatwise_app,seatwise_as_of,last_login\n\
        {first}{suffix}\n{second}{suffix}\n"
    );
    let compare = |input: &str, reference: &str, candidate: &str| {
        host.compare_reader(
            "office",
            input.as_bytes(),
            reference.as_bytes(),
            candidate.as_bytes(),
            "2026-01-31".parse().unwrap(),
        )
    };
    let protected = saved.replace(",false,", ",true,");
    assert_eq!(
        compare(&roster, &saved, &protected).unwrap().json()["changed_assignments"],
        2
    );
    let one_protected = saved.replacen(",false,", ",true,", 1);
    assert!(compare(&roster, &saved, &one_protected).is_err());
    assert!(compare(&roster, &saved, &saved.replacen("2026-01-28", "", 1)).is_err());
    let local = roster.replacen(",false,", ",true,", 1);
    assert_eq!(
        compare(&local, &one_protected, &protected).unwrap().json()["changed_assignments"],
        1
    );
}

#[test]
fn connector_replay_binds_frozen_evidence_and_policy_not_the_candidate_or_paths() {
    use seatwise::apps::{ConnectorExports, portfolio::Workspace};

    let settings = include_str!("../examples/connector.toml");
    let roster = include_str!("../examples/connector.roster.csv");
    let original = include_str!("../examples/connector.signals.csv");
    let changed = original.replace("2025-10-09", "2025-10-08");
    let replay =
        |profile: &str, people: &str, reference: &str, candidate: &str, pin: Option<&str>| {
            Workspace::from_files([("seatwise.d/workshop.toml", profile.as_bytes())])
                .unwrap()
                .replay_connector(
                    "workshop",
                    people.as_bytes(),
                    ConnectorExports::Files {
                        format: "signals-v1",
                        period: Some(120),
                        licenses: None,
                        reference: reference.as_bytes(),
                        candidate: candidate.as_bytes(),
                    },
                    "2026-01-31".parse().unwrap(),
                    pin,
                )
        };
    let baseline = replay(settings, roster, original, original, None).unwrap();
    assert!(baseline.comparison.matches() && !baseline.reference_checked);
    let pin = Some(baseline.reference_pin.as_str());
    let relocated = settings
        .replace("joined.csv", "review.csv")
        .replace("examples/connector.grants.csv", "roles.csv");
    let drift = replay(&relocated, roster, original, &changed, pin).unwrap();
    assert!(drift.reference_checked && !drift.comparison.matches());
    assert_ne!(baseline.candidate_sha256, drift.candidate_sha256);
    assert_eq!(drift.json()["changed_assignments"], 1);
    let relaxed = settings.replace("days = 90", "days = 100");
    let unprotected = roster.replace(",true,", ",false,");
    let other_layout = settings.replace(
        "{ bound = \"examples/connector.grants.csv\" }",
        "\"grants.csv\"",
    );
    for (profile, people, data) in [
        (settings, roster, changed.as_str()),
        (&relaxed, roster, original),
        (&other_layout, roster, original),
        (settings, &unprotected, original),
    ] {
        assert!(
            replay(profile, people, data, data, None)
                .unwrap()
                .comparison
                .matches()
        );
        assert!(
            replay(profile, people, data, data, pin)
                .unwrap_err()
                .contains("reference changed")
        );
    }
}

#[test]
fn frozen_connector_evidence_requires_the_same_candidate_and_comparison_context() {
    use seatwise::apps::{ConnectorExports, portfolio::Workspace};

    let settings = include_str!("../examples/connector.toml");
    let roster = include_bytes!("../examples/connector.roster.csv");
    let legacy = include_bytes!("../examples/connector.signals.csv");
    let bound = include_str!("../examples/connector.signals-v2.csv");
    let check = |settings: &str, data: &str, reference: Option<&str>, expected: Option<&str>| {
        Workspace::from_files([("seatwise.d/workshop.toml", settings.as_bytes())])
            .unwrap()
            .connector_evidence(
                "workshop",
                roster,
                ConnectorExports::Files {
                    format: "signals-v1-to-v2",
                    period: Some(120),
                    licenses: None,
                    reference: legacy,
                    candidate: data.as_bytes(),
                },
                "2026-01-31".parse().unwrap(),
                reference,
                expected,
            )
    };
    let frozen = check(settings, bound, None, None).unwrap();
    let pin = Some(frozen.comparison_pin.as_str());
    let reference = Some(frozen.replay.reference_pin.as_str());
    let relocated = settings.replace("joined.csv", "archived.csv");
    let repeated = check(&relocated, bound, reference, pin).unwrap();
    assert!(repeated.comparison_checked && repeated.replay.reference_checked);
    assert!(repeated.replay.comparison.matches());
    assert_eq!(repeated.json()["comparison_pin"], frozen.comparison_pin);
    let reformatted = bound.trim_end();
    assert_ne!(bound, reformatted);
    assert!(
        check(settings, reformatted, reference, None)
            .unwrap()
            .replay
            .comparison
            .matches()
    );
    assert!(check(settings, reformatted, reference, pin).is_err());
    let changed = settings.replace("days = 90", "days = 100");
    assert!(check(&changed, bound, None, pin).is_err());
    assert!(check(settings, bound, pin, pin).is_err());
}

#[test]
fn connector_streams_cannot_hide_excess_bytes_after_valid_records() {
    use seatwise::apps::evidence::{self, Action, Policy, Rule};
    use seatwise::apps::grants::Grants;
    use std::io::{Read, repeat};

    let day = "2026-01-31".parse().unwrap();
    let inventory = b"email,license,protected,assigned_on,last_active\n\
        kit@example.com,pro,false,2024-01-01,2025-12-01\n";
    let policy = Policy {
        licenses: BTreeMap::from([("pro".into(), Rule::new(Action::Review))]),
        ..Policy::default()
    };
    let grants = include_bytes!("../examples/connector.grants.csv");
    let padded = |csv: &'static [u8], extra: u64| {
        csv.chain(repeat(b'\n').take(64 * 1024 * 1024 - csv.len() as u64 + extra))
    };
    let evaluate = |extra| evidence::evaluate(padded(inventory, extra), &policy, day);
    let read = |extra| Grants::read_bound(padded(grants, extra), "custom", "workshop", day);
    assert_eq!(evaluate(0).unwrap().len(), 1);
    assert!(read(0).is_ok());
    assert!(evaluate(1).is_err());
    assert!(read(1).is_err());
}

#[test]
fn offline_format_discovery_matches_the_frozen_workshop_exports() {
    use seatwise::apps::{collector, grants::schema};

    let activity = collector::formats_json();
    let grants = schema::formats_json();
    let layout = activity["formats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|layout| layout["format"] == "signals-v2")
        .unwrap();
    let fields = layout["fixed_columns"].as_array().unwrap();
    let header = include_str!("../examples/connector.signals-v2.csv")
        .lines()
        .next()
        .unwrap();
    assert!(
        header
            .split(',')
            .take(fields.len())
            .eq(fields.iter().map(|f| f.as_str().unwrap()))
    );
    assert_eq!(
        fields.last().unwrap(),
        &layout["specification"]["sha256_column"]
    );

    let bound = grants["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|file| file["key"] == "bound-flat")
        .unwrap();
    let mut records = include_str!("../examples/connector.grants.csv").lines();
    let headers: Vec<_> = records.next().unwrap().split(',').collect();
    assert!(
        bound["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_str().unwrap())
            .eq(headers.iter().copied())
    );
    let column = |name| headers.iter().position(|&field| field == name).unwrap();
    for row in records {
        let values: Vec<_> = row.split(',').collect();
        let routes = &grants["flat_routes"][values[column("owner")]];
        assert!(
            routes
                .as_array()
                .unwrap()
                .iter()
                .any(|kind| kind == values[column("kind")])
        );
    }
}

#[test]
fn collector_upgrade_compares_all_dates_but_never_relaxes_a_reviewed_mapping() {
    use seatwise::apps::{ConnectorComparison, collector, portfolio::Workspace};

    let profile = include_str!("../examples/connector.toml");
    let reference = include_str!("../examples/connector.signals.csv");
    let candidate = include_str!("../examples/connector.signals-v2.csv");
    let formats = collector::formats();
    for csv in [reference, candidate] {
        let mut lines = csv.lines();
        let header = lines.next().unwrap();
        let key = lines.next().unwrap().split_once(',').unwrap().0;
        let layout = formats.iter().find(|f| f.format == key).unwrap();
        assert_eq!(
            header,
            format!(
                "{},last_use,last_login,last_export",
                layout.fixed_columns.join(",")
            )
        );
    }
    let compare = |settings: &str, legacy: &str, bound: &str| {
        Workspace::from_files([("seatwise.d/workshop.toml", settings.as_bytes())])
            .unwrap()
            .compare_collector_upgrade(
                "workshop",
                include_bytes!("../examples/connector.roster.csv"),
                legacy.as_bytes(),
                bound.as_bytes(),
                "2026-01-31".parse().unwrap(),
                120,
            )
    };
    assert!(compare(profile, reference, candidate).unwrap().matches());
    // Two dates change for one protected user; the other change fills a blank.
    let changed = candidate
        .replace("2025-10-10,2025-10-09", "2025-10-09,2025-10-08")
        .replace("2025-10-16,", "2025-10-16,2025-10-15");
    assert!(matches!(
        compare(profile, reference, &changed).unwrap(),
        ConnectorComparison::Report {
            format: "signals-v1-to-v2",
            assignments: 4,
            changed_assignments: 2,
        }
    ));
    let pinned = profile.replace(
        "[policy]",
        "[policy]\ncollector_spec_sha256='76d1ff545db6ac5315c5a123bead644b3011c9a3165f32cc224d58c5bb7f2ee7'",
    );
    let saved = Workspace::from_files([("seatwise.d/workshop.toml", pinned.as_bytes())]).unwrap();
    let setup = saved.collection_plan().unwrap();
    let row = &setup.profiles["workshop"];
    assert_eq!(row.formats, ["signals-v2"]);
    assert_eq!(row.required_import, Some("signals-v2"));
    assert_eq!(row.grant_inputs, ["bound-flat"]);
    assert_eq!(row.inventory, Some("csv"));
    assert!(compare(&pinned, reference, candidate).is_err());
    assert!(compare(profile, candidate, reference).is_err());
    let remapped = profile.replace(
        "premium_activity = \"last_export\"",
        "bundled_activity = ['last_export']",
    );
    assert!(compare(&remapped, reference, candidate).is_err());
    assert!(
        compare(
            profile,
            reference,
            &candidate.replace("tay@example.com,pro,76d1", "tay@example.com,pro,86d1")
        )
        .is_err()
    );
}

#[test]
fn saved_roster_is_local_to_a_subscription_and_separate_from_grant_continuity() {
    use seatwise::apps::portfolio::{
        CheckBlocker, InputStatus, MappedPin, Schedule, SchedulePins, Workspace,
    };

    let day = "2026-01-31".parse().unwrap();
    let schedule = Schedule::default();
    let settings = include_str!("../examples/connector.toml");
    let grants = include_bytes!("../examples/connector.grants.csv");
    let workspace = Workspace::from_files([
        ("seatwise.d/workshop.toml", settings.as_bytes()),
        ("joined.csv", JOINED),
        ("examples/connector.grants.csv", grants.as_slice()),
    ])
    .unwrap();
    let pin = workspace
        .check_schedule_with_pin(day, schedule, None)
        .unwrap()
        .mapped_pin
        .unwrap();
    let guarded = format!("scheduled_roster_sha256='{pin}'\n{settings}");
    let inputs = [
        ("seatwise.d/workshop.toml", guarded.as_bytes()),
        ("joined.csv", JOINED),
        ("examples/connector.grants.csv", grants.as_slice()),
    ];
    let bound = Workspace::from_files(inputs).unwrap();
    let ownership = "e1c04906c57fdc2dfdd9efd2a8d46cf0a978a7726bf99167a1d58c649b1540af";
    bound
        .run_schedule_with_ownership_pin(day, schedule, ownership)
        .unwrap();
    let capture = SchedulePins {
        mapped: Some(MappedPin::Ownership(None)),
        ..Default::default()
    };
    let pins = workspace
        .check_schedule_with_roster_pin(day, schedule, capture, "workshop")
        .unwrap();
    assert_eq!(pins.ownership_pin.as_deref(), Some(ownership));
    assert_eq!(pins.roster_pin.as_deref(), Some(pin.as_str()));
    let unrelated = [
        ("seatwise.d/other.toml", b"version=1\napplication='custom'\nworkspace='other'\ncsv='other.csv'\nas_of='2026-01-31'\n[policy]\nowner='manual'".as_slice()),
        ("other.csv", b"email,license,assigned_on,protected,last_active\nkit@example.com,pro,2020-01-01,true,\n".as_slice()),
    ];
    let both = Workspace::from_files(inputs.into_iter().chain(unrelated)).unwrap();
    assert!(both.scheduled(day).is_ok());
    let capture_one =
        |key| both.check_schedule_with_roster_pin(day, schedule, SchedulePins::default(), key);
    assert_eq!(capture_one("workshop").unwrap().json()["roster_pin"], pin);
    assert!(!capture_one("other").unwrap().ready());
    assert!(capture_one("unknown").is_err());
    let replacement = guarded.replace(&pin, ownership);
    let mut updated = inputs;
    updated[0].1 = replacement.as_bytes();
    let changed = Workspace::from_files(updated.into_iter().chain(unrelated)).unwrap();
    let check = changed.check_schedule(day, schedule).unwrap();
    assert_eq!(check.profiles["workshop"], InputStatus::RosterMismatch);
    assert_ne!(
        check.profiles["other"],
        InputStatus::UnidentifiedAssignments
    );
    assert_eq!(check.scheduled_attention, Err(CheckBlocker::Assignments));
    assert!(changed.run_schedule(day, schedule).is_err());
    assert!(changed.audit(day).is_ok());
    let changed = Workspace::from_files(updated).unwrap();
    let blocked = changed
        .check_schedule_with_roster_pin(day, schedule, capture, "workshop")
        .unwrap();
    assert!(blocked.ownership_pin.is_none() && blocked.roster_pin.is_none() && !blocked.ready());
}

#[test]
fn previous_collector_output_and_grant_pin_replay_without_regenerating_the_baseline() {
    use seatwise::apps::{
        SourceKind,
        portfolio::{CheckBlocker, History, Schedule, Workspace},
    };

    let day = "2026-01-31".parse().unwrap();
    let pin = "e1c04906c57fdc2dfdd9efd2a8d46cf0a978a7726bf99167a1d58c649b1540af";
    let profile = (
        "seatwise.d/workshop.toml",
        include_bytes!("../examples/connector.toml").as_slice(),
    );
    let grants = include_str!("../examples/connector.grants.csv");
    let files = |assignments| {
        [
            profile,
            ("joined.csv", JOINED),
            ("examples/connector.grants.csv", assignments),
        ]
    };
    let workspace = Workspace::from_files(files(grants.as_bytes())).unwrap();
    let joined = workspace
        .import_report(
            "workshop",
            SourceKind::Collector,
            include_bytes!("../examples/connector.roster.csv"),
            include_bytes!("../examples/connector.signals.csv"),
            day,
            120,
        )
        .unwrap();
    assert_eq!(joined, JOINED);
    let scheduled = workspace
        .run_schedule_with_ownership_pin(day, Schedule::default(), pin)
        .unwrap();
    let mut history = History::new(day);
    history.add(&scheduled.summary_json).unwrap();
    let overview = history.by_application(day).unwrap();
    let app = &overview.applications["custom"];
    assert_eq!(
        (app.assigned, app.changes, app.reviews, app.keeps),
        (4, 1, 1, 2)
    );
    assert_eq!(app.without_estimate, 1);

    // The protected person's grant changed, but the roster and proposal did not.
    let changed = grants.replace("assignment-9", "new-9");
    let rerouted = Workspace::from_files(files(changed.as_bytes())).unwrap();
    assert_eq!(
        rerouted.scheduled(day).unwrap().summary_json,
        scheduled.summary_json
    );
    let check = rerouted
        .check_schedule_with_ownership_pin(day, Schedule::default(), Some(pin))
        .unwrap();
    assert_eq!(
        check.scheduled_attention,
        Err(CheckBlocker::GrantContinuity)
    );
    assert!(check.ownership_pin.is_none());
}

// Captured with catalog v50 (675dfe8), not generated by the current writer.
// The sheet remains readable even when the underlying audit needs refreshing.
const SENT: &[u8] = br#"{
  "kind": "manual_review_decisions",
  "version": 1,
  "audit_sha256": "3ff786b738a6227609e18102c3d9f26d794c5df16277258999d79e83da155b14",
  "items": [
    {
      "proposal": {
        "profile": "workshop",
        "record": 2,
        "license": "pro",
        "action": "downgrade",
        "target": "basic",
        "owner": "okta",
        "access_loss_review": false
      },
      "decision": "pending",
      "reference": null
    },
    {
      "proposal": {
        "profile": "workshop",
        "record": 5,
        "license": "pro",
        "action": "downgrade",
        "target": "basic",
        "owner": "direct",
        "access_loss_review": false
      },
      "decision": "pending",
      "reference": null
    }
  ]
}"#;

#[test]
fn a_resumed_review_preserves_the_earlier_sheet_and_completed_decisions() {
    let pin = "2d315ede43dce81eccf6ad3657d74bd5eba44306090d8c488100048759d60bb2";
    let mut first = DecisionSheet::parse_pinned(SENT, pin).unwrap();
    assert_eq!(first.export().unwrap().0, SENT);
    first
        .record("workshop", 2, Decision::Declined, Some("case-4"))
        .unwrap();
    let mut reply = DecisionSheet::parse(&first.to_json().unwrap()).unwrap();
    reply
        .record("workshop", 5, Decision::Accepted, Some("case-5"))
        .unwrap();
    let counts = first.check_response(&reply).unwrap();
    assert_eq!(
        (counts.declined, counts.accepted, counts.pending),
        (1, 1, 0)
    );
    assert!(reply.check_response(&first).is_err());
    for (decision, reference) in [
        (Decision::Declined, Some("other")),
        (Decision::Accepted, Some("case-4")),
        (Decision::Pending, None),
    ] {
        reply.record("workshop", 2, decision, reference).unwrap();
        assert!(first.check_response(&reply).is_err());
    }
}

// Original `review --app ops --record 2` and `snapshot --app ops` bytes.
// Never regenerate these with the parser under test on catalog revisions.
const WORKLIST: &[u8] = br#"{
  "application_guidance": "Manual review only. Configure entitlement rules before proposing changes.",
  "checks": [
    "Obtain approval. Recheck stable identity, current license, ownership, protections, billing and dependencies. Stop on drift.",
    "Snapshot grants and prepare recovery. Review data retention, ownership transfer and continuity before any access loss.",
    "For a downgrade establish and verify the destination first. Never delete accounts or disable an organization identity.",
    "Verify effective access and billing after synchronization. Record the outcome; reconcile before retrying."
  ],
  "items": [
    {
      "access_loss_review": false,
      "action": "unassign",
      "classification": "inactive",
      "grant": null,
      "kind": "mapped",
      "license": "paid",
      "owner": "direct",
      "reason": "all configured activity outside window",
      "record": 2,
      "route": "Confirm no upstream authority. Review the assignment in the application admin console.",
      "target": null
    }
  ],
  "kind": "manual_review_only",
  "plan": "unknown",
  "profile": "ops",
  "review_id": "6def3877223c39e583c55ec775e11c4e2df3c666137b4301d052dc8aeb1ded2c",
  "selected_scenario": {
    "activity_gaps": false,
    "application": "custom",
    "as_of": "2026-12-31",
    "audited": 2,
    "billing": null,
    "changes": 1,
    "excluded": 0,
    "keeps": 1,
    "limitation": null,
    "opportunities": {
      "inactive": 1,
      "overlicensed": null,
      "underutilized": 0
    },
    "quarantined": 0,
    "reviews": 0,
    "workspace": "ops"
  },
  "version": 2
}"#;
const BEFORE: &[u8] = concat!(
    r#"{"kind":"manual_assignment_snapshot","version":1,"captured_on":"2026-12-31","#,
    r#""worklist_sha256":"0c586d653029a79c30547ce554e5cba76db58d64beba101ae479da656c1a23a2","#,
    r#""all":false,"profiles":{"ops":{"review_id":"6def3877223c39e583c55ec775e11c4e2df3c666137b4301d052dc8aeb1ded2c","#,
    r#""inventory_date":"2026-12-31","baseline":{"application":"custom","workspace":"ops","account":null,"users":{"#,
    r#""first":{"email_sha256":"1ab5a40b36ac9ed4997413438142abbd35ae1438e052e93984a8de3a044bd95a","#,
    r#""assignments":[{"record":2,"license":"paid","action":"unassign","target":null}]},"#,
    r#""second":{"email_sha256":"13c78eca2833c70c6844f23dac40d82709b8c4fc63a4b233cc1bb23bebcbc8e2","#,
    r#""assignments":[{"record":3,"license":"paid","action":null,"target":null}]}}}}}}"#,
).as_bytes();
const PIN: &str = "5bae11496851356b638ffe059db9ce49371284686bc51caa30bbdf28b11cb73f";
const EFFECTIVE: &[u8] =
    b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
    custom,ops,,2026-12-31,first,lee@example.com,paid,false,true,false\n\
    custom,ops,,2026-12-31,second,jo@example.com,paid,false,true,false\n";

// Saved by the c21d90e CLI, not re-encoded from the current comparison.
const RECEIPT: &[u8] = br#"{
  "coverage": "whole_inventory",
  "inventory_date": "2026-12-31",
  "kind": "manual_evidence_comparison",
  "matched": 1,
  "needs_review": 1,
  "observations_sha256": "88bdf10e54e6d60a1cff2ae8cbf39c79e0e3d997c31f91c287aea270243729ae",
  "observed_date": "2026-12-31",
  "profile": "ops",
  "records": {
    "2": "matches",
    "3": "differs"
  },
  "review_id": "6def3877223c39e583c55ec775e11c4e2df3c666137b4301d052dc8aeb1ded2c",
  "selected_records": [
    2
  ],
  "snapshot_sha256": "5bae11496851356b638ffe059db9ce49371284686bc51caa30bbdf28b11cb73f",
  "version": 3,
  "worklist_sha256": "0c586d653029a79c30547ce554e5cba76db58d64beba101ae479da656c1a23a2"
}"#;
const RECEIPT_PIN: &str = "39f179fbf296c5eb6e5edda23a54b20cbbe8d0742f48f36a1761cd036860f3f5";

#[test]
fn prior_cli_middleware_simulation_and_bound_receipt_replay_without_current_settings() {
    use seatwise::apps::{middleware::compare_dry_run, verification::Replay};

    // Frozen before extracting the records writer from the adc27e4 CLI. Never
    // regenerate the old review ID from the current package or catalog version.
    let request = br#"{
  "account": "orgA",
  "application": "custom",
  "as_of": "2027-01-01",
  "authority_id": "flowA",
  "instructions": "Have the provisioning workflow owner review the source mapping and a dry run. Do not override the downstream application.",
  "items": [
    {
      "action": "unassign",
      "grant_id": "rule1",
      "license": "pro",
      "record": 2,
      "target": null,
      "user_id": "app-1"
    }
  ],
  "kind": "middleware_review_only",
  "profile": "ops",
  "review_id": "e5be1af51e8ca7474a9146a6396bf086ae31f99eb9feb88057e3d71cd1c0e30f",
  "version": 1,
  "workspace": "ops"
}"#;
    let effects = concat!(
        r#"{"kind":"middleware_dry_run","version":1,"#,
        r#""worklist_sha256":"7029db5405f30702f3fd9934d4c467dca611a32e5b5529f1f06d150543d90bfe","#,
        r#""application":"custom","workspace":"ops","account":"orgA","authority_id":"flowA","#,
        r#""as_of":"2027-01-01","complete":true,"effects":[{"user_id":"app-1","grant_id":"rule1","#,
        r#""license":"pro","action":"unassign","target":null,"access_active":true,"admin":false}]}"#
    )
    .as_bytes();
    let before = concat!(
        r#"{"kind":"middleware_assignment_snapshot","version":2,"captured_on":"2027-01-01","#,
        r#""worklist_sha256":"7029db5405f30702f3fd9934d4c467dca611a32e5b5529f1f06d150543d90bfe","#,
        r#""dry_run_sha256":"f14a7b398a3cd055f79b32daa76b1a155baa831ef199df0a7ea043b103246c26","#,
        r#""decisions":{"audit_sha256":"264aac3207e36b0830b76bbe2f5cb856b8c8f40c0d27154cd86e036669724606","#,
        r#""sheet_sha256":"9559da987d953020c04a1989e99bd8df8f9306826e2c467be06dece112ed1699"},"#,
        r#""all":false,"profiles":{"ops":{"review_id":"e5be1af51e8ca7474a9146a6396bf086ae31f99eb9feb88057e3d71cd1c0e30f","#,
        r#""inventory_date":"2027-01-01","baseline":{"application":"custom","workspace":"ops","account":"orgA","users":{"#,
        r#""app-1":{"email_sha256":"049c9049a6f2f3c25473fc1cc91e66fef0c035abcc977e3113add91ebcaf95db","#,
        r#""assignments":[{"record":2,"license":"pro","action":"unassign","target":null}]},"#,
        r#""app-2":{"email_sha256":"d0537194ad3999416482f4f6da78ad331406b65896b815210c0d0ee4507f64ac","#,
        r#""assignments":[{"record":3,"license":"pro","action":null,"target":null}]}}}}}}"#
    ).as_bytes();
    let receipt = br#"{
  "coverage": "whole_inventory",
  "decisions": {
    "audit_sha256": "264aac3207e36b0830b76bbe2f5cb856b8c8f40c0d27154cd86e036669724606",
    "sheet_sha256": "9559da987d953020c04a1989e99bd8df8f9306826e2c467be06dece112ed1699"
  },
  "dry_run_sha256": "f14a7b398a3cd055f79b32daa76b1a155baa831ef199df0a7ea043b103246c26",
  "inventory_date": "2027-01-01",
  "kind": "manual_evidence_comparison",
  "matched": 2,
  "needs_review": 0,
  "observations_sha256": "a26bfab38f073d096289b1ef7c66781313dbc06445739a1a71751d9e9c270861",
  "observed_date": "2027-01-01",
  "profile": "ops",
  "records": {
    "2": "matches",
    "3": "matches"
  },
  "review_id": "e5be1af51e8ca7474a9146a6396bf086ae31f99eb9feb88057e3d71cd1c0e30f",
  "selected_records": [
    2
  ],
  "snapshot_sha256": "a205e5a630f0b12ef1d3c9b28fd70e62d4f9f23e62a4855ba84fe0ed404400aa",
  "version": 6,
  "worklist_sha256": "7029db5405f30702f3fd9934d4c467dca611a32e5b5529f1f06d150543d90bfe"
}"#;
    let observed =
        b"application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,ops,orgA,2027-01-01,app-1,lee@example.com,pro,false,true,false\n\
        custom,ops,orgA,2027-01-01,app-2,jo@example.com,pro,true,true,false\n";
    assert!(
        compare_dry_run(request, effects, "2027-01-01".parse().unwrap())
            .unwrap()
            .exact_match()
    );
    let replay = Replay::parse_pinned(
        before,
        "a205e5a630f0b12ef1d3c9b28fd70e62d4f9f23e62a4855ba84fe0ed404400aa",
        request,
        receipt,
        "f885821bb5630eb61af88583a0f79c6b0beeb0ec3413c694d34806d24afeb286",
        "2027-04-01".parse().unwrap(),
    )
    .unwrap();
    let summary = replay
        .check(&BTreeMap::from([("ops", observed.as_slice())]))
        .unwrap();
    let outcomes = &summary.applications["custom"];
    assert_eq!((summary.matched, summary.needs_review), (2, 0));
    assert_eq!(outcomes.selected.matched, 1);
    assert_eq!(outcomes.unselected.as_ref().unwrap().matched, 1);

    // Independently encoded after the application receipt. No current rules or profiles.
    let grants = concat!(
        r#"{"kind":"middleware_observations","version":1,"#,
        r#""receipt_sha256":"f885821bb5630eb61af88583a0f79c6b0beeb0ec3413c694d34806d24afeb286","#,
        r#""application":"custom","workspace":"ops","account":"orgA","authority_id":"flowA","#,
        r#""as_of":"2027-01-01","complete":true,"observations":[{"user_id":"app-1","grant_id":"rule1","#,
        r#""license":"pro","source_grants":[],"target":null,"target_grants":[],"#,
        r#""identity_active":true,"access_active":true,"admin":false,"dedicated":true}]}"#
    );
    let pin = "1c716258af37ea4cad60a84f5e74a61cd3f618676297851c961152cc87140375";
    let both = replay
        .check_with_middleware(observed, grants.as_bytes(), pin)
        .unwrap();
    assert!(both.exact_match());
    assert_eq!(both.middleware.matched, 1);
    // Independent receiver implementation: compact route, sorted two-space envelope.
    let route = concat!(
        r#"{"kind":"middleware_route","version":1,"#,
        r#""snapshot_sha256":"a205e5a630f0b12ef1d3c9b28fd70e62d4f9f23e62a4855ba84fe0ed404400aa","#,
        r#""application":"custom","workspace":"ops","account":"orgA","authority_id":"flowA","#,
        r#""grant_id":"rule1","license":"pro","action":"unassign","target":null,"#,
        r#""target_grant_id":null,"dedicated":true,"preserves_access":true}"#
    )
    .as_bytes();
    let route_pin = "4959c346812838069b68a3e3607bcfddbe89fb0a75be35567208d25c87984e28";
    assert!(
        replay
            .check_with_route(observed, grants.as_bytes(), pin, route, route_pin)
            .unwrap()
            .exact_match()
    );
    let evidence = seatwise::apps::middleware::SubmissionEvidence {
        worklist: request,
        worklist_sha256: "7029db5405f30702f3fd9934d4c467dca611a32e5b5529f1f06d150543d90bfe",
        route,
        route_sha256: route_pin,
        snapshot_sha256: "a205e5a630f0b12ef1d3c9b28fd70e62d4f9f23e62a4855ba84fe0ed404400aa",
    };
    let submitted = r#"{
  "as_of": "2027-01-01",
  "kind": "middleware_submission",
  "request_id": "dd375f00277b22ed9db67163d60166147ce43bc365437e750423e58b77377c69",
  "requires_receiver_approval": true,
  "route": {
    "account": "orgA",
    "action": "unassign",
    "application": "custom",
    "authority_id": "flowA",
    "dedicated": true,
    "grant_id": "rule1",
    "kind": "middleware_route",
    "license": "pro",
    "preserves_access": true,
    "snapshot_sha256": "a205e5a630f0b12ef1d3c9b28fd70e62d4f9f23e62a4855ba84fe0ed404400aa",
    "target": null,
    "target_grant_id": null,
    "version": 1,
    "workspace": "ops"
  },
  "route_sha256": "4959c346812838069b68a3e3607bcfddbe89fb0a75be35567208d25c87984e28",
  "user_id": "app-1",
  "version": 1,
  "worklist_sha256": "7029db5405f30702f3fd9934d4c467dca611a32e5b5529f1f06d150543d90bfe"
}"#;
    let digest = "10e13f0b7228c63e0e61aa84a420541a45ebd22beb80dca9dcc679f2c49ff2e0";
    let day = "2027-01-01".parse().unwrap();
    assert_eq!(
        evidence.check(day, submitted.as_bytes(), digest).unwrap(),
        "dd375f00277b22ed9db67163d60166147ce43bc365437e750423e58b77377c69"
    );
    let received = evidence.inspect(day, submitted.as_bytes(), digest).unwrap();
    assert_eq!(received.scope().account, Some("orgA"));
    assert_eq!(received.authority_id(), "flowA");
    assert_eq!(received.user_id(), "app-1");
    assert_eq!(
        received.action(),
        seatwise::apps::evidence::Action::Unassign
    );
    assert_eq!(received.source(), ("pro", "rule1"));
    assert_eq!(received.destination(), None);
    let current = "as_of,application,workspace,account,user_id,email,license,owner,kind,authority_id,grant_id\n\
        2027-01-01,custom,ops,orgA,app-1,lee@example.com,pro,middleware,middleware,flowA,rule1\n";
    let current_pin = "37a7e7dfbed0cb70de9a5574afb70cf2e6348a034b4ed0ad07797a8575386133";
    assert!(
        received
            .matches_grants(current.as_bytes(), current_pin)
            .unwrap()
    );
    let access = "application,workspace,account,as_of,user_id,email,license,assigned,access_active,admin\n\
        custom,ops,orgA,2027-01-01,app-1,lee@example.com,pro,true,true,false\n";
    let access_pin = "0b7b45fddaa422fb018a59a29fe1e681e5445d43d394858c9ffce052bfa927fa";
    // Independently encoded journal v1. The application and grant observations
    // for this comparison must cover both original users, not just the selected one.
    let protected =
        "2027-01-01,custom,ops,orgA,app-2,jo@example.com,pro,middleware,middleware,flowA,rule2\n";
    let before_grants = format!("{current}{protected}");
    let after_grants = format!("{}\n{protected}", current.lines().next().unwrap());
    let before_app =
        format!("{access}custom,ops,orgA,2027-01-01,app-2,jo@example.com,pro,true,true,false\n");
    let log = concat!(
        r#"{"attempt":{"access_sha256":"2ed9d6409cf3ae7bba78c9ca44be17c424ca0da89751a94005a7f76846abe5a0","#,
        r#""as_of":"2027-01-01","grants_sha256":"68748d7fe44582aaa5cddeba8f8df29385c4711ee908f171197d6f3dc622364d","#,
        r#""request_id":"dd375f00277b22ed9db67163d60166147ce43bc365437e750423e58b77377c69","#,
        r#""submission_sha256":"10e13f0b7228c63e0e61aa84a420541a45ebd22beb80dca9dcc679f2c49ff2e0"},"event":"started","version":1}"#, "\n",
        r#"{"access_sha256":"a26bfab38f073d096289b1ef7c66781313dbc06445739a1a71751d9e9c270861","event":"verified","#,
        r#""grants_sha256":"121f28cd95cdd00964282941471ec5841f1df83b34692ff518e22bb8b6d29960","receipt_json":RECEIPT,"#,
        r#""receipt_sha256":"f885821bb5630eb61af88583a0f79c6b0beeb0ec3413c694d34806d24afeb286","version":1,"#,
        r#""workflow_sha256":"1c716258af37ea4cad60a84f5e74a61cd3f618676297851c961152cc87140375"}"#, "\n",
    ).replace("RECEIPT", &format!("{:?}", std::str::from_utf8(receipt).unwrap()));
    let check_journal = |original: &str, digest: &str| {
        replay.check_receiver(
            observed,
            grants.as_bytes(),
            pin,
            route,
            route_pin,
            seatwise::apps::middleware::receiver::ReceiverJournal {
                journal: log.as_bytes(),
                journal_sha256: digest,
                before_app: before_app.as_bytes(),
                before_grants: original.as_bytes(),
                after_grants: after_grants.as_bytes(),
            },
        )
    };
    let log_pin = "f6a6297920e1e470cb1abe95754d13ee0a6f69b2a2b64c3f7087a7fafb8c1a62";
    assert!(
        check_journal(&before_grants, log_pin)
            .unwrap()
            .exact_match()
    );
    assert!(check_journal(current, log_pin).is_err());
    assert!(check_journal(&before_grants, route_pin).is_err());
    let compare = |csv: &str, pin| {
        received.matches_current_access(current.as_bytes(), current_pin, csv.as_bytes(), pin)
    };
    assert!(compare(access, access_pin).unwrap());
    let admin = access.replace("false", "true");
    assert!(compare(&admin, access_pin).is_err());
    assert!(
        !compare(
            &admin,
            "139af18df7e3d70704ca135f61037d207eea39ed556d29ae09d7684b37be4ff4"
        )
        .unwrap()
    );
    let replaced = current.replace("rule1", "other-rule");
    assert!(
        received
            .matches_grants(replaced.as_bytes(), current_pin)
            .is_err()
    );
    assert!(
        !received
            .matches_grants(
                replaced.as_bytes(),
                "1445090611eec8400377b2abc44735e717ba15475f92b8b6841a750791b43e68",
            )
            .unwrap()
    );
    assert!(
        evidence
            .check("2027-01-02".parse().unwrap(), submitted.as_bytes(), digest)
            .is_err()
    );
    let changed = submitted.replace("app-1", "app-9");
    assert!(
        evidence
            .check(
                day,
                changed.as_bytes(),
                "49afaa153bda915834864d0ef705f35c2b80b196a06d87285b55b61fd976824e"
            )
            .is_err()
    );
    for (rule, changed_pin) in [
        (
            "rule1",
            "472799a2fad999b48b68f8bb106350a37dc7bf7ebef6bda6f2952d0c730906f1",
        ),
        (
            "other",
            "df7f9a3a22cb8ef03c1ec83cbef8f3586d7455ff7a0ff40e2c4ecd2d4b487848",
        ),
    ] {
        let stale = grants.replacen("[]", &format!(r#"["{rule}"]"#), 1);
        assert!(
            replay
                .check_with_middleware(observed, stale.as_bytes(), pin)
                .is_err()
        );
        let both = replay
            .check_with_middleware(observed, stale.as_bytes(), changed_pin)
            .unwrap();
        assert_eq!(both.effective.matched, 2);
        assert_eq!(both.middleware.differs, 1);
        assert!(!both.exact_match());
    }
    assert!(
        replay
            .check_with_middleware(
                observed,
                effects,
                "f14a7b398a3cd055f79b32daa76b1a155baa831ef199df0a7ea043b103246c26"
            )
            .is_err()
    );
}

#[test]
fn expired_observations_can_reproduce_but_not_replace_the_historical_receipt() {
    use seatwise::apps::verification::Replay;

    let later = "2027-04-01".parse().unwrap();
    let original = "2026-12-31".parse().unwrap();
    assert!(Snapshot::parse_pinned(BEFORE, PIN, WORKLIST, Some("ops"), original, later).is_err());
    let parse =
        |day, digest: &str| Replay::parse_pinned(BEFORE, PIN, WORKLIST, RECEIPT, digest, day);
    assert!(parse("2026-12-30".parse().unwrap(), RECEIPT_PIN).is_err());
    assert!(parse(later, PIN).is_err());
    let replay = parse(later, &RECEIPT_PIN.to_ascii_uppercase()).unwrap();
    assert!(
        replay
            .check_with_middleware(EFFECTIVE, RECEIPT, RECEIPT_PIN)
            .unwrap_err()
            .contains("whole-inventory middleware")
    );
    let summary = replay.check(&BTreeMap::from([("ops", EFFECTIVE)])).unwrap();
    assert_eq!(summary.observed_date, "2026-12-31");
    assert_eq!((summary.matched, summary.needs_review), (1, 1));
    let outcomes = &summary.applications["custom"];
    assert_eq!(outcomes.selected.matched, 1);
    assert_eq!(outcomes.unselected.as_ref().unwrap().differs, 1);
    let changed = std::str::from_utf8(EFFECTIVE)
        .unwrap()
        .replace("lee@", "Lee@");
    // Same normalized email and totals, but different evidence bytes.
    assert!(
        replay
            .check(&BTreeMap::from([("ops", changed.as_bytes())]))
            .is_err()
    );
    assert!(
        replay
            .check(&BTreeMap::from([("ops", EFFECTIVE), ("extra", EFFECTIVE)]))
            .is_err()
    );
    assert!(replay.check(&BTreeMap::new()).is_err());
}

#[test]
fn offline_replay_reports_the_unintended_loss_without_disclosing_identities() {
    let day = "2026-12-31".parse().unwrap();
    let snapshot = Snapshot::parse_pinned(
        BEFORE,
        &PIN.to_ascii_uppercase(),
        WORKLIST,
        Some("ops"),
        day,
        day.tomorrow().unwrap(),
    )
    .unwrap();
    assert!(snapshot.profiles().eq(["ops"]));
    let whole = Coverage::WholeInventory;
    let templates = snapshot.templates(whole).unwrap();
    let blank = std::str::from_utf8(&templates["ops"]).unwrap();
    assert!(blank.contains(",second,,paid,,,") && !blank.contains('@'));
    let mut evidence = BTreeMap::from([("ops", EFFECTIVE)]);
    assert!(snapshot.compare(&evidence, Coverage::Selection).is_err());
    let comparison = snapshot.compare(&evidence, whole).unwrap();
    assert_eq!((comparison.matched, comparison.needs_review), (1, 1));
    assert_eq!(
        comparison.export().unwrap(),
        (RECEIPT.to_vec(), RECEIPT_PIN.into())
    );
    let receipt = comparison.receipt;
    assert_eq!(receipt["version"], 3);
    assert_eq!(receipt["snapshot_sha256"], PIN);
    assert_eq!(receipt["records"]["2"], "matches");
    assert_eq!(receipt["records"]["3"], "differs");
    assert_eq!(receipt["selected_records"].to_string(), "[2]");
    let text = receipt.to_string();
    assert!(!text.contains('@') && !text.contains("first") && !text.contains("second"));
    evidence.insert("other", EFFECTIVE);
    assert!(snapshot.compare(&evidence, whole).is_err());
    evidence.clear();
    assert!(snapshot.compare(&evidence, whole).is_err());
}

#[test]
fn offline_replay_rejects_substitution_and_impossible_observation_dates() {
    let day = "2026-12-31".parse().unwrap();
    let one = Some("ops");
    let parse = |pin: &str, work: &[u8], profile, as_of, now| {
        Snapshot::parse_pinned(BEFORE, pin, work, profile, as_of, now)
    };
    assert!(parse(&"a".repeat(64), WORKLIST, one, day, day).is_err());
    assert!(parse(PIN, WORKLIST, None, day, day).is_err());
    assert!(parse(PIN, WORKLIST, Some("west"), day, day).is_err());
    let other = std::str::from_utf8(WORKLIST)
        .unwrap()
        .replace("direct", "manual");
    assert!(parse(PIN, other.as_bytes(), one, day, day).is_err());
    let next = day.tomorrow().unwrap();
    assert!(parse(PIN, WORKLIST, one, day.yesterday().unwrap(), day).is_err());
    assert!(parse(PIN, WORKLIST, one, next, day).is_err());
    assert!(parse(PIN, WORKLIST, one, day, next.tomorrow().unwrap()).is_err());
}
