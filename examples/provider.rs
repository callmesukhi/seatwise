//! A synthetic Rust directory adapter and a CLI-compatible inventory.
//! Run `cargo run --locked --example provider` to print the example JSON.

use jiff::{Timestamp, tz::TimeZone};
use seatwise::Seat;
use seatwise::provider::{
    Comparison, Control, Error, Export, Group, Mapping, Membership, Origin, SeatGroups, Source,
    User,
};

struct Example;

impl Source for Example {
    fn group(&self, id: &str) -> Result<Group, Error> {
        let name = match id {
            "g1" => "Designers",
            "g2" => "Developers",
            "g3" => "Collaborators",
            "g4" => "Viewers",
            _ => return Err(Error::Invalid),
        };
        Ok(Group {
            id: id.into(),
            name: name.into(),
            control: Control::Static,
        })
    }

    fn user(&self, id: &str, _: &SeatGroups) -> Result<Option<User>, Error> {
        Ok((id == "u1").then(|| User {
            id: id.into(),
            email: "casey@example.com".into(),
            email_verified: Some(true),
            active: true,
            memberships: vec![Membership {
                group_id: "g1".into(),
                origin: Origin::Direct,
            }],
        }))
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ids = SeatGroups::new("g1".into(), "g2".into(), "g3".into(), "g4".into())?;
    let mapping = Mapping::inspect(&Example, &ids)?;
    let email = "casey@example.com".parse()?;
    assert_eq!(
        mapping.compare("u1", &email, Seat::Full)?,
        Comparison::Direct
    );

    // Only this fictional inventory is safe to print. Store real exports privately.
    let export = Export {
        version: 1,
        as_of: TimeZone::UTC
            .to_datetime(Timestamp::now())
            .date()
            .to_string(),
        directory_id: "example".into(),
        figma_tenant_id: "123".into(),
        groups: mapping
            .groups()
            .iter()
            .map(|(_, group)| group.clone())
            .collect(),
        users: vec![Example.user("u1", &ids)?.ok_or(Error::Invalid)?],
    };
    println!("{}", serde_json::to_string_pretty(&export)?);
    Ok(())
}
