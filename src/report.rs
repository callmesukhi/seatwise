//! Assignment inventory and financial projections. Pricing never drives an audit.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::Serialize;

use crate::audit::{audit_records, recent};
use crate::config::{Billing, BillingModel};
use crate::people::Role;
use crate::seat_requirements::MAPPING_VERSION;
use crate::{Config, Decision, People, Recommendation, Seat};

// Only the aggregate is serializable. Exporters must opt in to individual evidence.
pub(crate) struct Report {
    pub summary: Summary,
    pub records: Vec<(usize, Recommendation)>,
}

#[derive(Serialize)]
pub(crate) struct Summary {
    pub as_of: String,
    pub mapping_version: &'static str,
    pub audited: usize,
    pub excluded: usize,
    pub quarantined: usize,
    pub changes: usize,
    pub reviews: usize,
    pub keeps: usize,
    pub non_scim_changes: usize,
    pub usage: Vec<Usage>,
    pub transitions: Vec<Transition>,
    pub seats: [Inventory; Seat::ALL.len()],
    pub billing: Option<Estimate>,
    pub limitation: Option<String>,
    pub activity_gaps: bool,
}

#[derive(Serialize, Default)]
pub(crate) struct Usage {
    pub population: String,
    pub paid_active: usize,
    pub seats: BTreeMap<&'static str, Counts>,
}

#[derive(Serialize, serde::Deserialize, Default)]
pub(crate) struct Counts {
    pub assigned: usize,
    pub projected: usize,
}

impl Usage {
    pub fn paid(&self) -> usize {
        self.seats
            .iter()
            .filter(|(s, _)| **s != Seat::View.as_str())
            .map(|(_, c)| c.assigned)
            .sum()
    }
}

#[derive(Serialize)]
pub(crate) struct Transition {
    pub current: &'static str,
    pub target: &'static str,
    pub count: usize,
}

#[derive(Serialize)]
pub(crate) struct Inventory {
    pub seat: Seat,
    pub assigned: usize,
    pub projected: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monthly_price_cents: Option<u32>,
    #[serde(flatten)]
    pub capacity: Option<Capacity>,
}

#[derive(Serialize)]
pub(crate) struct Capacity {
    pub purchased: usize,
    pub unused_now: usize,
    pub reusable_after: usize,
    pub additional_needed: usize,
}

// Even a 64-bit assignment count times a u32 price, annualized across all
// tiers, fits in i128. A negative saving is an increase, not a zero saving.
#[derive(Serialize)]
pub(crate) struct Estimate {
    pub currency: String,
    pub current_monthly_cents: i128,
    pub projected_monthly_cents: i128,
    #[serde(flatten)]
    pub impact: Impact,
}

#[derive(Serialize)]
#[serde(tag = "model", rename_all = "snake_case")]
pub(crate) enum Impact {
    Prepaid {
        immediate_savings_cents: i128,
        additional_monthly_cost_cents: i128,
        unused_annual_cost_cents: i128,
        annual_renewal_savings_cents: i128,
    },
    PerAssignment {
        next_month_savings_cents: i128,
    },
}

impl Report {
    pub fn audit(people: &People, config: &Config, as_of: Date, departments: bool) -> Self {
        Self::for_records(people, config, as_of, departments, |_| true)
    }

    // Filter decisions, not the underlying roster: excluded people still use seats.
    pub fn for_records(
        people: &People,
        config: &Config,
        as_of: Date,
        departments: bool,
        include: impl Fn(usize) -> bool,
    ) -> Self {
        let records: Vec<_> = audit_records(people, config, as_of)
            .filter(|(person, _)| include(person.record))
            .map(|(person, rec)| (person.record, rec))
            .collect();
        let targets: BTreeMap<_, _> = records
            .iter()
            .filter_map(|(record, rec)| Some((*record, rec.proposed_change()?.target())))
            .collect();
        let mut usage = vec![
            Usage {
                population: "All".into(),
                ..Usage::default()
            },
            Usage {
                population: "Guests".into(),
                ..Usage::default()
            },
        ];
        let mut by_department = BTreeMap::<Option<&str>, Usage>::new();
        let mut non_scim_changes = 0;
        let mut seats = Seat::ALL.map(|seat| Inventory {
            seat,
            assigned: 0,
            projected: 0,
            monthly_price_cents: None,
            capacity: None,
        });
        // An excluded person still occupies a seat. Only proposals move assignments.
        for person in people.rows() {
            let target = targets.get(&person.record).copied().unwrap_or(person.seat);
            if target != person.seat && person.scim_provisioned != Some(true) {
                non_scim_changes += 1;
            }
            let active = person.seat.is_paid()
                && person.usage.iter().any(|u| {
                    let days = config.inactivity_days().for_product(u.product);
                    [u.last_seen, u.last_edit]
                        .into_iter()
                        .flatten()
                        .any(|d| recent(d, as_of, days))
                });
            let count = |group: &mut Usage| {
                group
                    .seats
                    .entry(person.seat.as_str())
                    .or_default()
                    .assigned += 1;
                group.seats.entry(target.as_str()).or_default().projected += 1;
                group.paid_active += usize::from(active);
            };
            count(&mut usage[0]);
            if person.role == Some(Role::Guest) {
                count(&mut usage[1]);
            }
            if departments {
                let key = config
                    .directory
                    .entry(&person.email, as_of)
                    .and_then(|entry| entry.department.as_deref());
                count(by_department.entry(key).or_default());
            }
            let tier = &mut seats[usize::from(person.seat.cost_rank())];
            tier.assigned += 1;
            seats[usize::from(target.cost_rank())].projected += 1;
        }
        usage.extend(by_department.into_iter().map(|(name, mut group)| {
            group.population = name.map_or_else(
                || "No department evidence".into(),
                |n| format!("Department: {n}"),
            );
            group
        }));
        let mut moves = BTreeMap::new();
        let mut changes = 0;
        let mut reviews = 0;
        let mut keeps = 0;
        for (_, rec) in &records {
            match rec.decision() {
                Decision::Change { change, .. } => {
                    changes += 1;
                    let (from, to) = (change.current(), change.target());
                    *moves.entry((from.as_str(), to.as_str())).or_default() += 1;
                }
                Decision::NeedsReview { .. } => reviews += 1,
                Decision::Keep { .. } => keeps += 1,
            }
        }
        seats.reverse();
        let quarantined = people.quarantined().len();
        let limitation = if quarantined > 0 {
            Some("Incomplete inventory: quarantined records are missing. No capacity or cost estimates.".into())
        } else {
            config.billing().and_then(|billing| {
                seats.iter().find_map(|row| {
                    let purchased = billing.purchased(row.seat)? as usize;
                    (purchased < row.assigned).then(|| format!(
                        "{}: {} assigned exceeds {purchased} purchased. Check billing.purchased before estimating capacity or costs.",
                        row.seat, row.assigned
                    ))
                })
            })
        };
        let billing = config
            .billing()
            .filter(|_| limitation.is_none())
            .map(|billing| estimate(billing, &mut seats));
        let summary = Summary {
            as_of: as_of.to_string(),
            mapping_version: MAPPING_VERSION,
            audited: records.len(),
            excluded: people.rows().len() - records.len(),
            quarantined,
            changes,
            reviews,
            keeps,
            non_scim_changes,
            usage,
            transitions: moves
                .into_iter()
                .map(|((current, target), count)| Transition {
                    current,
                    target,
                    count,
                })
                .collect(),
            seats,
            billing,
            limitation,
            activity_gaps: people.header().activity_gaps().next().is_some(),
        };
        Self { summary, records }
    }
}

fn estimate(billing: &Billing, seats: &mut [Inventory]) -> Estimate {
    let mut current = 0;
    let mut projected = 0;
    let mut unused = 0;
    let mut additional = 0;
    for row in seats {
        let rate = billing.monthly_price_cents(row.seat);
        row.monthly_price_cents = Some(rate);
        let cost = |count: usize| count as i128 * i128::from(rate);
        projected += cost(row.projected);
        if let Some(purchased) = billing.purchased(row.seat) {
            let purchased = purchased as usize;
            let capacity = Capacity {
                purchased,
                unused_now: purchased - row.assigned,
                reusable_after: purchased.saturating_sub(row.projected),
                additional_needed: row.projected.saturating_sub(purchased),
            };
            current += cost(purchased);
            unused += cost(capacity.unused_now);
            additional += cost(capacity.additional_needed);
            row.capacity = Some(capacity);
        } else {
            current += cost(row.assigned);
        }
    }
    let impact = match billing.model() {
        BillingModel::Prepaid => Impact::Prepaid {
            immediate_savings_cents: 0,
            additional_monthly_cost_cents: additional,
            unused_annual_cost_cents: unused * 12,
            annual_renewal_savings_cents: (current - projected) * 12,
        },
        BillingModel::PerAssignment => Impact::PerAssignment {
            next_month_savings_cents: current - projected,
        },
    };
    Estimate {
        currency: billing.currency().to_owned(),
        current_monthly_cents: current,
        projected_monthly_cents: projected,
        impact,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::read_people;
    use jiff::civil::date;

    const PEOPLE: &str = include_str!("../examples/people.sample.csv");
    const PREPAID: &str = r#"
                [billing]
                model = "prepaid"
                currency = "USD"
                monthly_price_cents = { full = 2450, dev = 1000, collab = 500 }
                purchased = { full = 8, dev = 2, collab = 2 }
            "#;
    const ASSIGNED: &str = r#"
                [billing]
                model = "per_assignment"
                currency = "USD"
                monthly_price_cents = { full = 2450, dev = 1000, collab = 500 }
            "#;

    fn run(csv: &str, policy: &str) -> Report {
        let people = read_people(csv.as_bytes()).unwrap();
        let config = Config::from_toml_str(policy).unwrap();
        Report::audit(&people, &config, date(2026, 12, 20), false)
    }

    #[test]
    fn prepaid_does_not_pool_seats_or_credit_the_current_invoice() {
        let summary = run(PEOPLE, PREPAID).summary;
        assert_eq!(
            summary
                .seats
                .each_ref()
                .map(|r| (r.seat, r.assigned, r.projected)),
            [
                (Seat::Full, 7, 5),
                (Seat::Dev, 2, 3),
                (Seat::Collab, 2, 1),
                (Seat::View, 1, 3)
            ]
        );
        let [full, dev, _, view] = summary.seats;
        let full = full.capacity.unwrap();
        assert_eq!((full.unused_now, full.reusable_after), (1, 3));
        assert_eq!(dev.capacity.unwrap().additional_needed, 1);
        assert!(view.capacity.is_none());
        let estimate = summary.billing.unwrap();
        assert_eq!(estimate.current_monthly_cents, 22600);
        assert_eq!(estimate.projected_monthly_cents, 15750);
        assert!(matches!(
            estimate.impact,
            Impact::Prepaid {
                immediate_savings_cents: 0,
                additional_monthly_cost_cents: 1000,
                unused_annual_cost_cents: 29400,
                annual_renewal_savings_cents: 82200,
            }
        ));
    }

    #[test]
    fn excluded_paid_guests_keep_their_seats_and_do_not_shift_record_numbers() {
        let people = PEOPLE.replace("casey@example.com,member", "casey@example.com,guest");
        let report = run(
            &people,
            &format!("{ASSIGNED}\n[policies]\nguest_handling = 'exclude'"),
        );
        assert_eq!(report.summary.excluded, 2);
        assert_eq!(report.summary.usage[1].paid_active, 1);
        assert_eq!(report.summary.usage[1].seats["Full"].projected, 1);
        assert_eq!(report.records[2].0, 5);
        let estimate = report.summary.billing.unwrap();
        assert_eq!(estimate.current_monthly_cents, 20150);
        assert_eq!(estimate.projected_monthly_cents, 17200);
        assert!(matches!(
            estimate.impact,
            Impact::PerAssignment {
                next_month_savings_cents: 2950
            }
        ));
    }

    #[test]
    fn a_more_expensive_tier_can_increase_the_next_bill() {
        let mut lines = PEOPLE.lines();
        let header = lines.next().unwrap();
        let editor = lines
            .find(|line| line.contains("blake@example.com"))
            .unwrap();
        let csv = format!("{header}\n{}", editor.replace(",Full,", ",View,"));
        let estimate = run(&csv, ASSIGNED).summary.billing.unwrap();
        assert!(matches!(
            estimate.impact,
            Impact::PerAssignment {
                next_month_savings_cents: -2450
            }
        ));
    }

    #[test]
    fn incomplete_or_inconsistent_stock_withholds_estimates_not_decisions() {
        for report in [
            run(&format!("{PEOPLE}\nshort,row"), PREPAID),
            run(PEOPLE, &PREPAID.replace("full = 8", "full = 6")),
            run(&format!("{PEOPLE}\nshort,row"), ASSIGNED),
        ] {
            assert_eq!(report.summary.changes, 3);
            assert!(report.summary.limitation.is_some());
            assert!(report.summary.billing.is_none());
            assert!(
                report
                    .summary
                    .seats
                    .iter()
                    .all(|row| row.capacity.is_none())
            );
        }
    }

    #[test]
    fn annualizing_large_contracts_does_not_wrap() {
        let policy = PREPAID
            .replace("2450", "4294967295")
            .replace("full = 8", "full = 4294967295");
        let estimate = run(PEOPLE, &policy).summary.billing.unwrap();
        let max = i128::from(u32::MAX);
        let Impact::Prepaid {
            annual_renewal_savings_cents,
            ..
        } = estimate.impact
        else {
            panic!("expected prepaid terms");
        };
        assert_eq!(annual_renewal_savings_cents, ((max - 5) * max - 500) * 12);
    }
}
