use std::fs;

use super::*;
use crate::config::{BillingModel, GuestHandling, ProviderKind};
use crate::{ChangeDirection, ManagementMode};

fn setup(label: &str, lines: &[&str]) -> Result<Option<Config>> {
    let path = std::env::temp_dir().join(format!(
        "seatwise-setup-{}-{label}.toml",
        std::process::id()
    ));
    let input = format!("{}\n", lines.join("\n"));
    let mut answers = input.as_bytes();
    let mut out = Vec::new();
    let result = init(
        &mut Terminal {
            input: Some(&mut answers),
            out: &mut out,
            color: false,
        },
        &path,
        false,
    );
    if !path.exists() {
        result?;
        return Ok(None);
    }
    result.unwrap();
    let config = Config::load(&path).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    }
    fs::remove_file(path)?;
    let screen = String::from_utf8(out)?;
    assert!(screen.contains("[5/5]") && !screen.contains('@'));
    assert!(config.safety().dry_run() && config.policies().protect_admins());
    for direction in [ChangeDirection::Upgrade, ChangeDirection::Downgrade] {
        assert!(!config.policies().may_apply(direction));
    }
    Ok(Some(config))
}

#[test]
fn connecting_figma_records_the_edition_but_requires_separate_live_confirmation() {
    use FigmaPlan::{Enterprise, Organization, Professional};
    let path = std::env::temp_dir().join(format!("seatwise-plan-{}.toml", std::process::id()));
    let connect = |plan, answers: &str| {
        let mut out = Vec::new();
        let result = create(
            &mut Terminal {
                input: Some(&mut answers.as_bytes()),
                out: &mut out,
                color: false,
            },
            &path,
            Start::Subscription(plan),
        );
        (result, String::from_utf8(out).unwrap())
    };
    assert!(!connect(Some(Professional), "").0.unwrap());
    assert!(!path.exists());
    for plan in [None, Some(Organization), Some(Enterprise)] {
        let (saved, screen) = connect(plan, &"\n".repeat(10));
        assert!(saved.unwrap());
        assert_eq!(screen.contains("Management [1]"), plan == Some(Enterprise));
        let config = Config::load(&path).unwrap();
        assert_eq!(config.figma_plan(), plan);
        assert_eq!(config.mode(), ManagementMode::AuditOnly);
        assert!(config.safety().dry_run());
        fs::remove_file(&path).unwrap();
    }
    let (refused, screen) = connect(Some(Enterprise), "2\n\n");
    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("commercial Enterprise")
    );
    assert!(screen.contains("Confirm commercial") && !screen.contains("SAML tenant ID"));
    assert!(!path.exists());
}

#[test]
fn guided_setup_reprompts_out_of_range_values_and_keeps_safety_defaults() {
    assert_eq!(
        setup("defaults", &[""; 10]).unwrap().unwrap(),
        Config::default()
    );
    let config = setup(
        "audit",
        &["", "1", "120", "", "", "366", "0", "9", "2", "", "", "", ""],
    )
    .unwrap()
    .unwrap();
    assert_eq!(config.mode(), ManagementMode::AuditOnly);
    for product in Product::ALL {
        assert_eq!(config.inactivity_days().for_product(product), 120);
    }
    assert_eq!(config.policies().new_hire_grace_days(), 30);
    assert_eq!(config.policies().new_paid_seat_grace_days(), 0);
    assert_eq!(config.policies().guest_handling(), GuestHandling::Exclude);
    assert!(
        setup("cancel", &["", "", "", "", "", "", "", "", "", "n"])
            .unwrap()
            .is_none()
    );
}

#[test]
fn direct_setup_requires_enterprise_but_not_credentials_or_an_allowlist() {
    assert!(
        setup("other-plan", &["2", ""])
            .unwrap_err()
            .to_string()
            .contains("commercial Enterprise")
    );
    let mut answers = vec!["2", "yes", "123", "", "60", "y", "180"];
    answers.extend([""; 15]);
    let config = setup("direct", &answers).unwrap().unwrap();
    assert_eq!(config.mode(), ManagementMode::FigmaDirect);
    assert!(config.figma_direct().unwrap().allowed_user_ids().is_empty());
    assert_eq!(config.inactivity_days().for_product(Product::Design), 180);
    assert_eq!(config.inactivity_days().for_product(Product::DevMode), 60);
}

#[test]
fn offline_hybrid_setup_round_trips_routes_literal_labels_and_prepaid_terms() {
    let config = setup(
        "hybrid",
        &[
            "4",
            "y",
            "123",
            "figma, okta, google",
            "42, 43",
            "example.okta.com",
            "0oaExample",
            "",
            "y",
            "00gA",
            "00gB",
            "00gC",
            "00gD",
            "44",
            "C123",
            "g1",
            "g2",
            "g3",
            "g4",
            "45",
            "",
            "",
            "",
            "",
            "",
            "5",
            "y",
            "Ada@example.com",
            "On call",
            "Design.\"A\"",
            "dev",
            "",
            "2",
            "usd",
            "2450",
            "1000",
            "500",
            "8",
            "2",
            "2",
            "",
            "",
            "",
            "y",
        ],
    )
    .unwrap()
    .unwrap();
    assert_eq!(config.owner_for("42"), Some("figma_direct"));
    assert_eq!(config.owner_for("44"), Some("okta"));
    assert_eq!(config.owner_for("45"), Some("google"));
    assert_eq!(
        config.okta().unwrap().groups().unwrap().id(Seat::Dev),
        "00gB"
    );
    assert_eq!(
        config.providers()[&ProviderKind::Google]
            .groups()
            .id(Seat::Collab),
        "g3"
    );
    assert_eq!(config.safety().max_changes_per_run(), 5);
    assert!(config.policies().protected_groups().contains("on call"));
    assert_eq!(
        config.policies().minimum_seat_by_department()["design.\"a\""],
        Seat::Dev
    );
    assert_eq!(
        config.policies().protected_users()[0].as_str(),
        "ada@example.com"
    );
    let billing = config.billing().unwrap();
    assert_eq!(billing.model(), BillingModel::Prepaid);
    assert_eq!(billing.purchased(Seat::Full), Some(8));
    assert_eq!(billing.monthly_price_cents(Seat::Dev), 1000);
}

#[test]
fn setup_allows_deferred_mapping_but_rejects_cross_owner_ids_before_connecting() {
    let config = setup(
        "entra",
        &[
            "3",
            "y",
            "123",
            "entra",
            "11111111-1111-1111-1111-111111111111",
            "22222222-2222-2222-2222-222222222222",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "3",
            "EUR",
            "2000",
            "800",
            "400",
            "",
            "y",
        ],
    )
    .unwrap()
    .unwrap();
    assert!(config.entra().unwrap().groups().is_none());
    assert_eq!(
        config.billing().unwrap().model(),
        BillingModel::PerAssignment
    );
    let error = setup(
        "conflict",
        &[
            "4",
            "y",
            "123",
            "figma,onelogin",
            "42",
            "example",
            "1",
            "2",
            "3",
            "4",
            "42",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
        ],
    )
    .unwrap_err();
    assert!(error.to_string().contains("disjoint"));
}
