//! Figma assignment inventory and financial projections. Pricing never drives an audit.
//! For mapped and mixed portfolios, see [`crate::apps::portfolio`].

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde::Serialize;

use crate::audit::{audit_records, recent};
use crate::config::{Billing, BillingModel};
use crate::people::Role;
use crate::seat_requirements::MAPPING_VERSION;
use crate::{Config, Decision, People, Recommendation, Seat};

/// A read-only audit. Only the aggregate implements serialization.
pub struct Report {
    /// Inventory, decisions and optional projections for this scenario.
    pub summary: Summary,
    /// Private recommendations with their original CSV record numbers (header = 1).
    pub records: Vec<(usize, Recommendation)>,
}

/// Aggregate results without individual recommendations. Opt-in department
/// labels come from the directory and may themselves contain private information.
#[derive(Serialize)]
pub struct Summary {
    /// UTC export date, in YYYY-MM-DD format.
    pub as_of: String,
    /// Version of the Figma product-to-seat rules.
    pub mapping_version: &'static str,
    /// Number of decisions, including keeps and reviews.
    pub audited: usize,
    /// Accepted people left out of decisions but included in inventory.
    pub excluded: usize,
    /// Rejected rows missing from inventory.
    pub quarantined: usize,
    /// Seat changes proposed, not performed.
    pub changes: usize,
    /// Decisions requiring human review.
    pub reviews: usize,
    /// Decisions to retain the current seat.
    pub keeps: usize,
    /// Proposals without confirmed SCIM provisioning.
    pub non_scim_changes: usize,
    /// All users, guests and optional department groups. Populations overlap.
    pub usage: Vec<Usage>,
    /// Number of proposals per distinct seat movement.
    pub transitions: Vec<Transition>,
    /// All accepted assignments, from Full to View.
    pub seats: [Inventory; Seat::ALL.len()],
    /// Absent if no billing terms were supplied or the inventory cannot be priced.
    pub billing: Option<Estimate>,
    /// Reason estimates were withheld, if any.
    pub limitation: Option<String>,
    /// Whether the export has missing or unrecognized activity headers.
    pub activity_gaps: bool,
}

/// Utilization of an inventory population, including people excluded from decisions.
#[derive(Serialize, Default)]
pub struct Usage {
    /// Population label. Department names are present only when explicitly requested.
    pub population: String,
    /// Paid users with a recent product view or edit in the export.
    pub paid_active: usize,
    /// Current and projected counts keyed by Figma seat name.
    pub seats: BTreeMap<&'static str, Counts>,
}

/// Assignment counts before and after the proposed changes.
#[derive(Serialize, serde::Deserialize, Default)]
pub struct Counts {
    /// Current assignments.
    pub assigned: usize,
    /// Assignments if the proposals take effect.
    pub projected: usize,
}

impl Usage {
    /// Current paid assignments in this population.
    pub fn paid(&self) -> usize {
        self.seats
            .iter()
            .filter(|(s, _)| **s != Seat::View.as_str())
            .map(|(_, c)| c.assigned)
            .sum()
    }
}

/// A proposed movement between two different Figma seat types.
#[derive(Serialize)]
pub struct Transition {
    /// Current seat name.
    pub current: &'static str,
    /// Proposed seat name.
    pub target: &'static str,
    /// Number of people with this proposal.
    pub count: usize,
}

/// One tier of the inventory, whether or not any seats are in use.
#[derive(Serialize)]
pub struct Inventory {
    /// Figma seat type.
    pub seat: Seat,
    /// Current assignments.
    pub assigned: usize,
    /// Assignments if the proposals take effect.
    pub projected: usize,
    /// Monthly unit rate when pricing is available.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monthly_price_cents: Option<u32>,
    /// Prepaid stock for this tier, when known and consistent.
    #[serde(flatten)]
    pub capacity: Option<Capacity>,
}

/// Prepaid stock is not interchangeable between tiers.
#[derive(Serialize)]
pub struct Capacity {
    /// Committed seats of this type.
    pub purchased: usize,
    /// Unassigned seats before any changes.
    pub unused_now: usize,
    /// Total unused stock after the proposals, including existing spare seats.
    pub reusable_after: usize,
    /// Extra seats required beyond the existing commitment.
    pub additional_needed: usize,
}

/// Scenario estimates in hundredths of the currency. Negative savings are increases.
#[derive(Serialize)]
pub struct Estimate {
    /// Configured currency; no conversion is performed.
    pub currency: String,
    /// Current monthly equivalent, including unused prepaid seats.
    pub current_monthly_cents: i128,
    /// Monthly cost of projected assignments, not the next prepaid invoice.
    pub projected_monthly_cents: i128,
    /// Consequences under the configured billing model.
    #[serde(flatten)]
    pub impact: Impact,
}

/// Potential cost changes, not realized savings.
#[derive(Serialize)]
#[serde(tag = "model", rename_all = "snake_case")]
pub enum Impact {
    /// Reclaimed prepaid seats remain available until renewal.
    Prepaid {
        /// Always zero: a downgrade does not reduce the current commitment.
        immediate_savings_cents: i128,
        /// Monthly equivalent of required new purchases across all tiers.
        additional_monthly_cost_cents: i128,
        /// Annual cost of seats already unassigned.
        unused_annual_cost_cents: i128,
        /// Annual difference if renewing at projected quantities, including unused stock.
        annual_renewal_savings_cents: i128,
    },
    /// Charges follow actual assignments.
    PerAssignment {
        /// Current monthly cost minus projected monthly cost.
        next_month_savings_cents: i128,
    },
}

impl Report {
    /// Evaluate the People export on its UTC date. Pass `false` to omit department labels.
    /// Check [`Summary::limitation`] before interpreting missing estimates.
    pub fn audit(people: &People, config: &Config, as_of: Date, departments: bool) -> Self {
        Self::for_records(people, config, as_of, departments, |_| true)
    }

    /// Include decisions only for matching original CSV record numbers. All other
    /// accepted people retain their seats and still count toward inventory costs.
    /// This is a projection, not a validated selection or an approval.
    pub fn for_records(
        people: &People,
        config: &Config,
        as_of: Date,
        departments: bool,
        include: impl Fn(usize) -> bool,
    ) -> Self {
        let records = decisions(people, config, as_of, include);
        let summary = Summary::calculate(people, config, as_of, departments, &records, |_| true);
        Self { summary, records }
    }
}

fn decisions(
    people: &People,
    config: &Config,
    as_of: Date,
    include: impl Fn(usize) -> bool,
) -> Vec<(usize, Recommendation)> {
    audit_records(people, config, as_of)
        .filter(|(person, _)| include(person.record))
        .map(|(person, rec)| (person.record, rec))
        .collect()
}

impl Summary {
    /// Forecast only the specified proposed CSV records, subject to the configured
    /// limit. Unselected proposals count as keeps; reviews and exclusions remain
    /// visible. An empty selection models renewal without changing assignments.
    /// This does not authorize changes or establish the freshness of the export.
    pub fn for_selection(
        people: &People,
        config: &Config,
        as_of: Date,
        records: &[usize],
    ) -> Result<Self, &'static str> {
        let selected =
            crate::selected_records(records, config.safety().max_changes_per_run() as usize)?;
        let all = decisions(people, config, as_of, |_| true);
        let summary = Self::calculate(people, config, as_of, false, &all, |n| {
            selected.contains(&n)
        });
        if summary.changes != selected.len() {
            return Err("select only proposed records from this audit");
        }
        Ok(summary)
    }

    fn calculate(
        people: &People,
        config: &Config,
        as_of: Date,
        departments: bool,
        records: &[(usize, Recommendation)],
        selected: impl Fn(usize) -> bool,
    ) -> Self {
        let mut targets = BTreeMap::new();
        let mut moves = BTreeMap::new();
        let mut reviews = 0;
        for (record, rec) in records {
            match rec.decision() {
                Decision::Change { change, .. } if selected(*record) => {
                    let (from, to) = (change.current(), change.target());
                    targets.insert(*record, to);
                    *moves.entry((from.as_str(), to.as_str())).or_default() += 1;
                }
                Decision::NeedsReview { .. } => reviews += 1,
                Decision::Keep { .. } | Decision::Change { .. } => {}
            }
        }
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
        seats.reverse();
        Self {
            as_of: as_of.to_string(),
            mapping_version: MAPPING_VERSION,
            audited: records.len(),
            excluded: people.rows().len() - records.len(),
            quarantined: people.quarantined().len(),
            changes: targets.len(),
            reviews,
            keeps: records.len() - targets.len() - reviews,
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
            billing: None,
            limitation: None,
            activity_gaps: people.header().activity_gaps().next().is_some(),
        }
        .with_billing(config.billing())
    }

    /// Reprice the same inventory and decisions without reading new evidence.
    /// Pass `None` to remove estimates. Check [`Self::limitation`] before using
    /// the result: incomplete inventory or insufficient stock still blocks pricing.
    #[must_use]
    pub fn with_billing(mut self, terms: Option<&Billing>) -> Self {
        for row in &mut self.seats {
            row.monthly_price_cents = None;
            row.capacity = None;
        }
        self.limitation = if self.quarantined > 0 {
            Some("Incomplete inventory: quarantined records are missing. No capacity or cost estimates.".into())
        } else {
            terms.and_then(|billing| {
                self.seats.iter().find_map(|row| {
                    let purchased = billing.purchased(row.seat)? as usize;
                    (purchased < row.assigned).then(|| format!(
                        "{}: {} assigned exceeds {purchased} purchased. Check billing.purchased before estimating capacity or costs.",
                        row.seat, row.assigned
                    ))
                })
            })
        };
        self.billing = terms
            .filter(|_| self.limitation.is_none())
            .map(|billing| estimate(billing, &mut self.seats));
        self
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
    fn repricing_rechecks_stock_and_never_reuses_previous_capacity() {
        let assigned = Config::from_toml_str(ASSIGNED).unwrap();
        let short = Config::from_toml_str(&PREPAID.replace("full = 8", "full = 6")).unwrap();
        let summary = run(PEOPLE, PREPAID).summary.with_billing(short.billing());
        assert!(
            summary
                .limitation
                .as_ref()
                .unwrap()
                .contains("7 assigned exceeds 6 purchased")
        );
        assert!(summary.billing.is_none());
        assert!(
            summary
                .seats
                .iter()
                .all(|r| r.monthly_price_cents.is_none() && r.capacity.is_none())
        );
        let json = |s: Summary| serde_json::to_value(s).unwrap();
        let expected = json(run(PEOPLE, ASSIGNED).summary);
        assert_eq!(json(summary.with_billing(assigned.billing())), expected);
        assert_eq!(
            json(
                run(PEOPLE, PREPAID)
                    .summary
                    .with_billing(assigned.billing())
            ),
            expected
        );
        assert_eq!(
            json(run(PEOPLE, PREPAID).summary.with_billing(None)),
            json(run(PEOPLE, "").summary)
        );
        let incomplete = run(&format!("{PEOPLE}\nshort,row"), "")
            .summary
            .with_billing(assigned.billing());
        assert!(incomplete.billing.is_none() && incomplete.limitation.is_some());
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
