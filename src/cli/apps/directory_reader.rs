//! A separate OAuth credential and explicit read, never part of ownership checks.

use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use sha2::{Digest, Sha256};

use super::{Profile, Result, Terminal, check_collection_profile, load, write_private_file};
use crate::apps::evidence::Owner;
use crate::apps::grants::{EntraReader, OktaReader, check_reader_count};
use crate::cli::{credential::Credential, managed};
use crate::people::today;

#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("operation").required(true).args(["login", "logout", "check_only", "out"])))]
pub struct Options {
    /// Mapped profile with the matching directory owner and a reviewed [direct_check] map.
    profile: String,
    /// Store a separate read-only OAuth access token in the OS credential manager.
    #[arg(long)]
    login: bool,
    /// Forget this org and app's local reader token without revoking it.
    #[arg(long)]
    logout: bool,
    /// Check local settings and count limits, without credentials, network or output files.
    #[arg(long, requires = "expect_count")]
    check_only: bool,
    /// Read all direct assignments and save a new private v1 JSON file.
    #[arg(long, requires = "expect_count")]
    out: Option<PathBuf>,
    /// Independently confirmed total app users including protected people (1 to 50000).
    #[arg(long, conflicts_with_all = ["login", "logout"])]
    expect_count: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) enum Provider {
    Okta,
    Entra,
}

impl Provider {
    fn name(self) -> &'static str {
        match self {
            Self::Okta => "Okta",
            Self::Entra => "Entra",
        }
    }

    fn report(self) -> &'static str {
        match self {
            Self::Okta => "Okta app users",
            Self::Entra => "Entra app roles",
        }
    }
}

impl Options {
    pub(super) fn run(&self, ui: &mut Terminal<'_>, provider: Provider) -> Result<()> {
        let reader = Reader::open(&self.profile, provider)?;
        match (
            self.login,
            self.logout,
            self.check_only,
            &self.out,
            self.expect_count,
        ) {
            (true, false, false, None, None) => reader.login(ui),
            (false, true, false, None, None) => reader.credential.forget(ui),
            (false, false, true, None, Some(count)) => preflight(ui, provider, count),
            (false, false, false, Some(out), Some(count)) => reader.collect(ui, count, out),
            _ => Err("choose --login, --logout, or --check-only/--out with --expect-count".into()),
        }
    }
}

fn preflight(ui: &mut Terminal<'_>, provider: Provider, count: usize) -> Result<()> {
    check_reader_count(count)?;
    writeln!(
        ui.out,
        "Pinned {} map checked locally. Expecting {count} direct app users.\nNo credential read or vendor contacted. Count, assignments and permissions not verified.",
        provider.name()
    )?;
    Ok(())
}

enum Source {
    Okta(OktaReader),
    Entra(EntraReader),
}

struct Reader<'a> {
    key: &'a str,
    profile: Profile,
    source: Source,
    credential: Credential,
}

fn check_output(out: &Path) -> Result<()> {
    managed::check_new_json(out, "out")?;
    if out.is_symlink()
        || out
            .parent()
            .is_some_and(|p| !p.as_os_str().is_empty() && !p.is_dir())
    {
        return Err("choose a new .json file in an existing private directory".into());
    }
    Ok(())
}

pub(super) fn check_first_report(profile: &Profile) -> Result<&'static str> {
    let (provider, command) = match profile.policy.as_ref().map(|p| p.owner) {
        Some(Owner::Entra) => (Provider::Entra, ":entra-read"),
        Some(Owner::Okta) => (Provider::Okta, ":okta-read"),
        _ => return Err("choose a supported directory owner first".into()),
    };
    let check = profile
        .direct_check
        .as_ref()
        .ok_or("missing direct_check")?;
    check_output(&check.report)?;
    Reader::prepare(profile, provider)?;
    Ok(command)
}

impl<'a> Reader<'a> {
    fn open(key: &'a str, provider: Provider) -> Result<Self> {
        let profile = load(key)?;
        let (source, credential) = Self::prepare(&profile, provider)?;
        Ok(Self {
            key,
            profile,
            source,
            credential,
        })
    }

    fn prepare(profile: &Profile, provider: Provider) -> Result<(Source, Credential)> {
        let check = profile
            .direct_check
            .as_ref()
            .ok_or("configure a pinned direct_check with `seatwise app edit PROFILE` setting 18")?;
        let map = managed::read_artifact(&check.map, "directory assignment map", 1)?;
        Ok(match provider {
            Provider::Okta => {
                let reader = OktaReader::new(profile, &map)?;
                let credential = Credential {
                    service: "seatwise.app.okta-users",
                    account: reader.account(),
                    label: "Okta app users OAuth access",
                    login: "app okta-users <profile> --login",
                };
                (Source::Okta(reader), credential)
            }
            Provider::Entra => {
                let reader = EntraReader::new(profile, &map)?;
                let credential = Credential {
                    service: "seatwise.app.entra-roles",
                    account: reader.account(),
                    label: "Entra app roles Graph access",
                    login: "app entra-roles <profile> --login",
                };
                (Source::Entra(reader), credential)
            }
        })
    }

    fn login(&self, ui: &mut Terminal<'_>) -> Result<()> {
        self.credential.save(
            ui,
            "Token not verified. Only an explicit read contacts the provider.",
        )
    }

    fn collect(&self, ui: &mut Terminal<'_>, count: usize, out: &Path) -> Result<()> {
        self.collect_with(ui, count, out, || {
            Ok((crate::http::agent(), self.credential.read()?))
        })
    }

    fn collect_with(
        &self,
        ui: &mut Terminal<'_>,
        count: usize,
        out: &Path,
        connect: impl FnOnce() -> Result<(ureq::Agent, zeroize::Zeroizing<String>)>,
    ) -> Result<()> {
        check_reader_count(count)?;
        check_output(out)?;
        let day = today();
        let (provider, report) = {
            let (agent, token) = connect()?;
            match &self.source {
                Source::Okta(source) => (Provider::Okta, source.fetch(&agent, &token, day, count)?),
                Source::Entra(source) => {
                    (Provider::Entra, source.fetch(&agent, &token, day, count)?)
                }
            }
        };
        // Reopening also verifies the exact map against the configured digest.
        let current = Self::open(self.key, provider)?;
        check_collection_profile(Some(&self.profile), &current.profile)?;
        if today() != day {
            return Err("UTC date changed during directory collection; report not saved".into());
        }
        write_private_file(out, provider.report(), |mut file| {
            file.write_all(&report)?;
            file.sync_all()?;
            Ok(())
        })?;
        writeln!(
            ui.out,
            "Saved {count} direct {} for {day} UTC. Compare independently with `seatwise app ownership`.\nSHA-256: {}",
            provider.report(),
            crate::hex_digest(Sha256::digest(&report))
        )?;
        Ok(())
    }
}

pub(super) fn guided(ui: &mut Terminal<'_>, provider: Provider) -> Result<()> {
    let key = ui.prompt(&format!(
        "Profile with a pinned direct {} map (Enter to cancel):",
        provider.name()
    ))?;
    if key.is_empty() {
        return Ok(());
    }
    let reader = Reader::open(&key, provider)?;
    ui.step(&format!(
        "1 Check settings offline   2 Save read-only OAuth token   3 Read {}   4 Forget token",
        provider.report()
    ))?;
    match ui.prompt("Choose 1-4 (Enter to cancel):")?.as_str() {
        "" => Ok(()),
        "2" => reader.login(ui),
        "4" => reader.credential.forget(ui),
        choice @ ("1" | "3") => {
            let count = ui.prompt("Independently confirmed total app users (Enter to cancel):")?;
            if count.is_empty() {
                return Ok(());
            }
            let count = count.parse().map_err(|_| "expected a whole user count")?;
            preflight(ui, provider, count)?;
            if choice == "3" {
                let path = ui.prompt("New private .json path (:saved for the configured first report, Enter to cancel):")?;
                if path.is_empty() {
                    return Ok(());
                }
                let out = if path == ":saved" {
                    reader
                        .profile
                        .direct_check
                        .as_ref()
                        .ok_or("missing direct_check")?
                        .report
                        .as_path()
                } else {
                    Path::new(&path)
                };
                check_output(out)?;
                if ui.confirm(
                    &format!(
                        "Read all {} from {} into {} now?",
                        provider.report(),
                        reader.credential.account,
                        out.to_string_lossy().escape_debug()
                    ),
                    false,
                )? {
                    reader.collect(ui, count, out)?;
                } else {
                    writeln!(ui.out, "Cancelled. No credential read or vendor contacted.")?;
                }
            }
            Ok(())
        }
        _ => Err("choose 1-4 or Enter to cancel".into()),
    }
}

#[cfg(test)]
mod entra_tests;

#[cfg(test)]
mod okta_tests {
    use std::fs;

    use super::*;
    use crate::cli::apps::reader::tests::reader_workspace;
    use crate::figma::mock::{Reply, Requests, agent, response};
    use serde_json::{Value, json};

    const DOMAIN: &str = "seatwise-example.okta.com";
    const MAP: &str = "version=1\napplication='custom'\nworkspace='desk'\naccount='desk42'\n\
        domain='seatwise-example.okta.com'\napp_id='0oaDesk'\nattribute='licenseTier'\n\
        tiers.pro='Professional'\ntiers.basic='Basic'\n";
    const NEXT: &str = "https://seatwise-example.okta.com/api/v1/apps/0oaDesk/users?after=example%2Bcursor&limit=500";

    fn profile() -> String {
        format!(
            "version=1\napplication='custom'\nworkspace='desk'\naccount='desk42'\n\
             grants={{assignments='assignments.csv',memberships='members.csv'}}\n\
             [policy]\nowner='okta'\nlicenses.pro.inactive='review'\nlicenses.basic.inactive='keep'\n\
             [direct_check]\nmap='map.toml'\nmap_sha256='{}'\nreport='original.json'\n",
            crate::hex_digest(Sha256::digest(MAP))
        )
    }

    fn application() -> Value {
        json!({"id":"0oaDesk","status":"ACTIVE","label":"Private app","lastUpdated":"2025-01-01T00:00:00Z"})
    }

    fn app() -> Reply {
        response(200, application())
    }

    fn user(id: &str, tier: &str) -> Value {
        json!({
            "id":format!("00u{id}"),"externalId":format!("desk-{id}"),"scope":"USER",
            "status":"PROVISIONED","syncState":"SYNCHRONIZED",
            "profile":{"licenseTier":tier,"email":"rae@example.com","unrelated":[true,1]},
            "credentials":{"userName":"private"},"_links":{"self":{"href":"hidden"}}
        })
    }

    fn page(rows: Value, next: &str) -> Reply {
        let mut reply = response(200, rows)?;
        reply
            .headers_mut()
            .insert("link", format!("<{next}>; rel=\"next\"").parse().unwrap());
        Ok(reply)
    }

    #[test]
    fn saves_only_direct_report_fields_and_refuses_drift_or_overwrite() {
        reader_workspace("okta-users", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write("seatwise.d/desk.toml", profile()).unwrap();
            fs::write("map.toml", MAP).unwrap();
            let reader = Reader::open("desk", Provider::Okta).unwrap();
            assert!(Reader::open("desk", Provider::Entra).is_err());
            let path = Path::new("incoming/observed.json");
            let mut screen = Vec::new();
            let mut ui = Terminal {
                input: None,
                out: &mut screen,
                color: false,
            };
            let requests = Requests::default();
            let connect = || {
                let replies = [
                    app(),
                    page(json!([user("One", "Professional")]), NEXT),
                    response(200, json!([user("Two", "Basic")])),
                    app(),
                ];
                Ok((
                    agent(DOMAIN, "Bearer sample", replies, &requests),
                    zeroize::Zeroizing::new("sample".into()),
                ))
            };
            for count in [0, 50001] {
                assert!(
                    reader
                        .collect_with(&mut ui, count, path, || panic!("read credential"))
                        .is_err()
                );
            }
            reader
                .collect_with(&mut ui, 2, Path::new("missing/test.json"), || {
                    panic!("read credential")
                })
                .unwrap_err();
            reader
                .collect_with(&mut ui, 2, path, || {
                    fs::write("map.toml", format!("{MAP}\n")).unwrap();
                    connect()
                })
                .unwrap_err();
            assert!(!path.exists());
            fs::write("map.toml", MAP).unwrap();
            reader
                .collect_with(&mut ui, 2, path, || {
                    fs::write(
                        "seatwise.d/desk.toml",
                        profile().replace("original.json", "other.json"),
                    )
                    .unwrap();
                    connect()
                })
                .unwrap_err();
            assert!(!path.exists());
            fs::write("seatwise.d/desk.toml", profile()).unwrap();
            requests.lock().unwrap().clear();
            reader.collect_with(&mut ui, 2, path, connect).unwrap();
            assert!(
                reader
                    .collect_with(&mut ui, 2, path, || panic!("read credential"))
                    .is_err()
            );
            let log = requests.lock().unwrap();
            assert_eq!(log.len(), 4);
            assert!(
                log.iter()
                    .all(|req| req.method() == "GET" && req.body().is_empty())
            );
            assert_eq!(log[0].uri().path(), "/api/v1/apps/0oaDesk");
            assert_eq!(log[0].uri(), log[3].uri());
            assert_eq!(
                log[1].uri().path_and_query().unwrap().as_str(),
                "/api/v1/apps/0oaDesk/users?limit=500"
            );
            assert_eq!(log[2].uri().to_string(), NEXT);
            let saved = fs::read_to_string(path).unwrap();
            let output = String::from_utf8(screen).unwrap();
            assert!(output.contains(&crate::hex_digest(Sha256::digest(&saved))));
            let report: Value = serde_json::from_str(&saved).unwrap();
            assert_eq!(report["as_of"], today().to_string());
            assert_eq!(report["total"], 2);
            assert_eq!(report["pages"][0]["has_more"], true);
            assert_eq!(report["pages"][1]["has_more"], false);
            assert_eq!(
                report["pages"][1]["value"][0]["profile"],
                json!({"licenseTier":"Basic"})
            );
            for hidden in [
                "private",
                "@",
                "unrelated",
                "example%2Bcursor",
                "_links",
                "credentials",
                "Private app",
                "lastUpdated",
                "Bearer",
            ] {
                assert!(!saved.contains(hidden) && !output.contains(hidden));
            }
            for hidden in [
                DOMAIN,
                "0oaDesk",
                "00uOne",
                "desk-Two",
                "Basic",
                "Professional",
            ] {
                assert!(!output.contains(hidden));
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
            }
            let mut input = &b"desk\n3\n2\nnew.json\n\n"[..];
            let mut output = Vec::new();
            guided(
                &mut Terminal {
                    input: Some(&mut input),
                    out: &mut output,
                    color: false,
                },
                Provider::Okta,
            )
            .unwrap();
            assert!(
                String::from_utf8(output)
                    .unwrap()
                    .contains("Cancelled. No credential")
            );
            assert!(!Path::new("new.json").exists());
        });
    }

    #[test]
    fn rejects_partial_ambiguous_or_unsynchronized_okta_evidence() {
        let profile = Profile::parse("desk", &profile()).unwrap();
        let reader = OktaReader::new(&profile, MAP.as_bytes()).unwrap();
        let fetch = |replies: Vec<Reply>, count| {
            let agent = agent(DOMAIN, "Bearer sample", replies, &Requests::default());
            reader.fetch(&agent, "sample", today(), count).unwrap_err()
        };
        let first = user("One", "Professional");
        for (field, bad) in [
            ("scope", json!("GROUP")),
            ("status", json!("SUSPENDED")),
            ("externalId", Value::Null),
            ("syncState", json!("SYNCING")),
            ("profile", json!({"licenseTier":"Other"})),
            ("profile", json!({"licenseTier":null})),
            ("profile", json!({"licenseTier":["Basic"]})),
            ("profile", json!({"other":"Basic"})),
        ] {
            let mut row = first.clone();
            row[field] = bad;
            fetch(vec![app(), response(200, json!([row]))], 1);
        }
        let duplicate = format!("[{}]", first).replace(
            "\"licenseTier\":",
            "\"licenseTier\":\"Basic\",\"licenseTier\":",
        );
        let repeated = ureq::http::Response::builder()
            .status(200)
            .body(ureq::Body::builder().data(duplicate))
            .unwrap();
        fetch(vec![app(), Ok(repeated)], 1);
        fetch(
            vec![
                app(),
                page(json!([first]), NEXT),
                response(200, json!([first])),
            ],
            2,
        );
        fetch(vec![app(), response(200, json!([first]))], 2);
        fetch(vec![app(), page(json!([first]), NEXT)], 1);
        fetch(vec![app(), page(json!([]), NEXT)], 2);
        let mut other = user("Two", "Basic");
        other["externalId"] = first["externalId"].clone();
        fetch(vec![app(), response(200, json!([first, other]))], 2);
        fetch(
            vec![
                app(),
                page(json!([first]), NEXT),
                page(json!([user("Two", "Basic")]), NEXT),
            ],
            3,
        );
        for next in [
            "https://other.okta.com/api/v1/apps/0oaDesk/users?after=A",
            "https://seatwise-example.okta.com/api/v1/apps/0oaOther/users?after=A",
            &format!("{NEXT}&q=filter"),
            &format!("{NEXT}&expand=user"),
            &format!("{NEXT}&after=second"),
            "https://seatwise-example.okta.com/api/v1/apps/0oaDesk/users?limit=500",
        ] {
            fetch(vec![app(), page(json!([first]), next)], 2);
        }
        for (field, value) in [
            ("status", "INACTIVE"),
            ("id", "0oaOther"),
            ("lastUpdated", "2025-01-02T00:00:00Z"),
        ] {
            let mut changed = application();
            changed[field] = json!(value);
            fetch(
                vec![app(), response(200, json!([first])), response(200, changed)],
                1,
            );
        }
        for status in [302, 401, 403, 429, 500] {
            let error = fetch(vec![app(), response(status, json!({"error":"private"}))], 1);
            assert!(!error.contains("private"));
        }
    }
}
