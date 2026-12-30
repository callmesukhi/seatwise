//! Delivery is opt-in per invocation, never a side effect of an audit or an approval.

use std::path::PathBuf;

use clap::Subcommand;
use serde_json::{Value, json};

use super::{Result, Terminal, credential::Credential, history};
use crate::{Config, http};

/// Webhook credentials and delivery of aggregate events.
#[derive(Debug, Clone, PartialEq, Eq, Subcommand)]
pub enum NotifyCommand {
    /// Save a dedicated webhook bearer token in the OS credential manager.
    Login,
    /// Forget the token for the configured endpoint.
    Logout,
    /// Send one event. Use --preview to inspect it without credentials or network access.
    Send {
        /// Local summary JSON, not a report containing individual records.
        #[arg(
            long,
            required_unless_present = "snapshot",
            conflicts_with = "snapshot"
        )]
        report: Option<PathBuf>,
        /// Pre-change snapshot with the matching receipt beside it.
        #[arg(long, required_unless_present = "report")]
        snapshot: Option<PathBuf>,
        /// Print the exact JSON instead of delivering it.
        #[arg(long)]
        preview: bool,
    },
}

fn audit_event(month: &history::Month) -> Value {
    json!({
        "version": 1, "event": "seatwise.audit", "date": month.date.to_string(),
        "limited": month.limited, "counts": month.totals,
    })
}

pub(super) fn run(ui: &mut Terminal<'_>, config: &Config, command: &NotifyCommand) -> Result<()> {
    let url = config
        .webhook_url
        .as_deref()
        .ok_or("set webhook_url to an approved HTTPS endpoint")?;
    let credential = Credential {
        service: "seatwise.webhook",
        account: url.to_owned(),
        label: "Webhook bearer",
        login: "notify login",
    };
    match command {
        NotifyCommand::Login => credential.save(ui, "Only `notify send` delivers an event."),
        NotifyCommand::Logout => credential.forget(ui),
        NotifyCommand::Send {
            report,
            snapshot,
            preview,
        } => {
            let event = match (report, snapshot) {
                (Some(path), None) => audit_event(&history::load(path)?),
                (None, Some(path)) => history::batches::load(path)?.notification(),
                _ => return Err("choose either --report or --snapshot".into()),
            };
            if *preview {
                writeln!(ui.out, "{event}")?;
            } else {
                deliver(&http::agent(), url, &credential.read()?, event)?;
                writeln!(ui.out, "Webhook accepted the aggregate notification.")?;
            }
            Ok(())
        }
    }
}

fn deliver(agent: &ureq::Agent, url: &str, token: &str, event: Value) -> Result<()> {
    let auth = http::authorization("Bearer", token).ok_or("invalid webhook token")?;
    let response = agent
        .post(url)
        .header("Authorization", auth)
        .header("Content-Type", "application/json")
        .send(event.to_string())
        .map_err(|_| "webhook delivery outcome unknown; check the receiver before retrying")?;
    if !response.status().is_success() {
        return Err(format!(
            "webhook returned HTTP {}; check the receiver before retrying",
            response.status().as_u16()
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::figma::mock::{Requests, agent, response};

    #[test]
    fn webhook_rejects_ambiguous_destinations_and_sends_only_selected_totals() {
        let policy = |url| Config::from_toml_str(&format!("webhook_url = '{url}'"));
        let url = "https://notify.example.com/hooks/seatwise";
        assert!(policy(url).is_ok());
        for bad in [
            "http://notify.example.com/hook",
            "https://name@notify.example.com/path",
            "https://notify.example.com/hook?token=no",
            "https://notify.example.com/path#secret",
            "https://notify.example.com/../path",
            "https://notify.example.com:443/path",
            "https://127.0.0.1/path",
            "https://notify.example.com/%23",
        ] {
            assert!(policy(bad).is_err());
        }
        let mut report = json!({
            "as_of":"2026-12-20", "detail_level":"summary", "mapping_version":"private@example.com",
            "changes":0, "reviews":0, "keeps":1, "quarantined":0, "activity_gaps":false, "excluded":0,
            "audited":1, "transitions":[], "limitation":"private label", "other":["private@example.com"],
            "seats":crate::Seat::ALL.map(|s| json!({"seat":s, "assigned":usize::from(s.is_paid() && s == crate::Seat::Dev),"projected":usize::from(s == crate::Seat::Dev)}))
        });
        let event = audit_event(&history::parse(report.to_string().as_bytes()).unwrap());
        report["recommendations"] = json!([{"email":"person@example.com"}]);
        assert!(history::parse(report.to_string().as_bytes()).is_err());
        let requests = Requests::default();
        let replies =
            [202, 307, 401, 500].map(|status| response(status, json!("private@example.com")));
        let client = agent(
            "notify.example.com",
            "Bearer example-only",
            replies,
            &requests,
        );
        deliver(&client, url, "example-only", event.clone()).unwrap();
        for _ in 0..3 {
            let error = deliver(&client, url, "example-only", event.clone()).unwrap_err();
            assert!(!error.to_string().contains("example"));
        }
        let requests = requests.lock().unwrap();
        assert_eq!(requests.len(), 4);
        assert_eq!(requests[0].method(), "POST");
        assert_eq!(requests[0].uri().path(), "/hooks/seatwise");
        assert_eq!(
            serde_json::from_str::<Value>(requests[0].body()).unwrap(),
            json!({
                "version":1,"event":"seatwise.audit","date":"2026-12-20","limited":true,
                "counts":{"audited":1,"excluded":0,"quarantined":0,"changes":0,"reviews":0,"keeps":1,"activity_gaps":false}
            })
        );
    }
}
