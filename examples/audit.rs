//! Run the library on the bundled synthetic export, without any external services.

use seatwise::{Config, Decision, audit, read_people};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let people = read_people(&include_bytes!("people.sample.csv")[..])?;
    let config = Config::from_toml_str(include_str!("seatwise.toml"))?;
    let export_date = "2026-12-20".parse()?;

    for row in people.quarantined() {
        eprintln!("Record {}: {}", row.record, row.reason);
    }
    for rec in audit(&people, &config, export_date) {
        let user = rec.user();
        let seat = rec.current_seat();
        match rec.decision() {
            Decision::Keep { .. } => println!("{user}: keep {seat} ({})", rec.reason()),
            Decision::Change { change, .. } => println!("{change} ({})", rec.reason()),
            Decision::NeedsReview { gaps } => {
                println!("{user}: review {seat}");
                for gap in gaps.as_slice() {
                    println!("  - {gap}");
                }
            }
        }
    }
    Ok(())
}
