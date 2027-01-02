//! A separate OAuth credential and explicit read, never part of ownership checks.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use clap::Args;
use jiff::civil::Date;
use sha2::{Digest, Sha256};

use super::{Profile, Result, Terminal, check_collection_profile, load, write_private_file};
use crate::apps::evidence::Owner;
use crate::apps::grants::{DirectoryCheck, EntraReader, OktaReader, check_reader_count};
use crate::cli::{activity::trusted_inbox, credential::Credential, managed};
use crate::people::today;

#[derive(Debug, Clone, PartialEq, Eq, Args)]
#[command(group(clap::ArgGroup::new("operation").required(true).args(["login", "logout", "check_only", "out", "deliver"])))]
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
    /// Read direct assignments into today's new UTC file in the configured report_inbox.
    #[arg(long, requires = "expect_count")]
    deliver: bool,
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
            self.deliver,
            self.expect_count,
        ) {
            (true, false, false, None, false, None) => reader.login(ui),
            (false, true, false, None, false, None) => reader.credential.forget(ui),
            (false, false, true, None, false, Some(count)) => preflight(ui, provider, count),
            (false, false, false, Some(out), false, Some(count)) => {
                reader.collect(ui, count, Destination::File(out))
            }
            (false, false, false, None, true, Some(count)) => reader.collect(
                ui,
                count,
                Destination::Inbox(inbox_path(&reader.profile, today())?),
            ),
            _ => Err(
                "choose --login, --logout, or --check-only/--out/--deliver with --expect-count"
                    .into(),
            ),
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

pub(super) fn check_output(out: &Path) -> Result<()> {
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

fn direct_check(profile: &Profile) -> Result<&DirectoryCheck> {
    profile.direct_check.as_ref().ok_or_else(|| {
        "configure a pinned direct_check with `seatwise app edit PROFILE` setting 18".into()
    })
}

fn inbox_path(profile: &Profile, day: Date) -> Result<PathBuf> {
    let check = direct_check(profile)?;
    let inbox = check
        .report_inbox
        .as_ref()
        .ok_or("configure report_inbox in direct_check before using --deliver")?;
    let dir = trusted_inbox(inbox)?.canonicalize()?;
    if check.map.canonicalize()?.starts_with(&dir)
        || profile
            .inbox
            .iter()
            .chain(&profile.grant_inbox)
            .any(|inbox| inbox.canonicalize().is_ok_and(|path| path == dir))
    {
        return Err(
            "use a private report inbox separate from the map, inventory and grant inboxes".into(),
        );
    }
    let path = check.report_path(day)?;
    Ok(dir.join(path.file_name().ok_or("missing report filename")?))
}

enum Destination<'a> {
    File(&'a Path),
    Inbox(PathBuf),
}

impl<'a> Destination<'a> {
    fn saved(profile: &'a Profile) -> Result<Self> {
        match direct_check(profile)?.report.as_deref() {
            Some(path) => Ok(Self::File(path)),
            None => Ok(Self::Inbox(inbox_path(profile, today())?)),
        }
    }

    fn check(&self, profile: &Profile, day: Date) -> Result<&Path> {
        match self {
            Self::File(path) => {
                check_output(path)?;
                if let Some(dir) = &direct_check(profile)?.report_inbox {
                    let parent = path
                        .parent()
                        .filter(|p| !p.as_os_str().is_empty())
                        .unwrap_or(Path::new("."));
                    if dir.try_exists()? && dir.canonicalize()? == parent.canonicalize()? {
                        return Err("use --deliver for the report inbox or choose a separate --out directory".into());
                    }
                }
                Ok(path)
            }
            Self::Inbox(path) => {
                if *path != inbox_path(profile, day)? {
                    return Err(
                        "report inbox or UTC day changed; check the destination again".into(),
                    );
                }
                if path.try_exists()? || path.is_symlink() {
                    return Err("today's provider report already exists; use --out with a separate file for another read".into());
                }
                let stage = path.with_extension("tmp");
                if stage.try_exists()? || stage.is_symlink() {
                    return Err("provider report delivery in progress or interrupted; inspect the staging file".into());
                }
                Ok(path)
            }
        }
    }

    fn publish(
        &self,
        profile: &Profile,
        day: Date,
        provider: Provider,
        report: &[u8],
    ) -> Result<()> {
        let path = self.check(profile, day)?;
        let save = |mut file: fs::File| -> Result<()> {
            file.write_all(report)?;
            file.sync_all()?;
            Ok(())
        };
        if matches!(self, Self::File(_)) {
            return write_private_file(path, provider.report(), save);
        }
        // Only expose the dated file once the entire report is durable.
        let stage = path.with_extension("tmp");
        write_private_file(&stage, "provider report staging", |file| {
            save(file)?;
            if today() != day || path != inbox_path(profile, day)? {
                return Err("report inbox or UTC day changed during delivery".into());
            }
            fs::hard_link(&stage, path)
                .map_err(|e| format!("cannot deliver without overwriting: {e}"))?;
            Ok(())
        })?;
        fs::remove_file(stage)
            .map_err(|e| format!("report delivered, but cannot remove staging file: {e}"))?;
        Ok(())
    }
}

pub(super) fn check_first_report(profile: &Profile) -> Result<&'static str> {
    let (provider, command) = match profile.policy.as_ref().map(|p| p.owner) {
        Some(Owner::Entra) => (Provider::Entra, ":entra-read"),
        Some(Owner::Okta) => (Provider::Okta, ":okta-read"),
        _ => return Err("choose a supported directory owner first".into()),
    };
    Destination::saved(profile)?.check(profile, today())?;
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
        let check = direct_check(profile)?;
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

    fn collect(&self, ui: &mut Terminal<'_>, count: usize, out: Destination<'_>) -> Result<()> {
        self.collect_with(ui, count, out, || {
            Ok((crate::http::agent(), self.credential.read()?))
        })
    }

    fn collect_with(
        &self,
        ui: &mut Terminal<'_>,
        count: usize,
        out: Destination<'_>,
        connect: impl FnOnce() -> Result<(ureq::Agent, zeroize::Zeroizing<String>)>,
    ) -> Result<()> {
        check_reader_count(count)?;
        let day = today();
        out.check(&self.profile, day)?;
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
        out.publish(&current.profile, day, provider, &report)?;
        writeln!(
            ui.out,
            "Saved {count} direct {} for {day} UTC. Compare independently with `seatwise app ownership`.\nSHA-256: {}",
            provider.report(),
            crate::hex_digest(Sha256::digest(&report))
        )?;
        Ok(())
    }
}

pub(super) fn guided(
    ui: &mut Terminal<'_>,
    provider: Provider,
    entries: &[(String, Profile)],
) -> Result<()> {
    let owner = match provider {
        Provider::Okta => Owner::Okta,
        Provider::Entra => Owner::Entra,
    };
    let Some(key) = super::discovery::eligible_profile(
        ui,
        entries,
        &[],
        |p| {
            p.direct_check.is_some()
                && p.policy
                    .as_ref()
                    .is_some_and(|policy| policy.owner == owner)
        },
        &format!(
            "No pinned direct {} maps. Choose 10, setting 18 to configure one.",
            provider.name()
        ),
    )?
    else {
        return Ok(());
    };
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
                let path = ui.prompt("New private .json path (:saved for the configured file or today's report inbox delivery, Enter to cancel):")?;
                if path.is_empty() {
                    return Ok(());
                }
                let out = if path == ":saved" {
                    Destination::saved(&reader.profile)?
                } else {
                    Destination::File(Path::new(&path))
                };
                let target = out.check(&reader.profile, today())?;
                if ui.confirm(
                    &format!(
                        "Read all {} from {} into {} now?",
                        provider.report(),
                        reader.credential.account,
                        target.to_string_lossy().escape_debug()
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
    fn okta_delivery_requires_the_same_private_inbox_after_collection() {
        reader_workspace("okta-daily", || {
            fs::create_dir("seatwise.d").unwrap();
            fs::create_dir("incoming").unwrap();
            fs::write("map.toml", MAP).unwrap();
            let settings = profile().replace("report='original.json'", "report_inbox='incoming'");
            fs::write("seatwise.d/desk.toml", &settings).unwrap();
            let reader = Reader::open("desk", Provider::Okta).unwrap();
            let mut screen = Vec::new();
            let mut ui = Terminal {
                input: None,
                out: &mut screen,
                color: false,
            };
            let saved = || Destination::saved(&reader.profile).unwrap();
            let connect = || {
                let replies = [
                    app(),
                    response(200, json!([user("One", "Professional")])),
                    app(),
                ];
                Ok((
                    agent(DOMAIN, "Bearer sample", replies, &Requests::default()),
                    zeroize::Zeroizing::new("sample".into()),
                ))
            };
            let target = inbox_path(&reader.profile, today()).unwrap();
            assert!(
                reader
                    .collect_with(&mut ui, 1, Destination::File(&target), || panic!(
                        "read credential"
                    ))
                    .is_err()
            );
            #[cfg(unix)]
            {
                assert!(
                    reader
                        .collect_with(&mut ui, 1, saved(), || {
                            fs::rename("incoming", "original").unwrap();
                            std::os::unix::fs::symlink("original", "incoming").unwrap();
                            connect()
                        })
                        .is_err()
                );
                assert!(!target.exists());
                fs::remove_file("incoming").unwrap();
                fs::rename("original", "incoming").unwrap();
            }
            assert!(
                reader
                    .collect_with(&mut ui, 1, saved(), || {
                        fs::write(
                            "seatwise.d/desk.toml",
                            settings.replace("incoming", "other"),
                        )
                        .unwrap();
                        connect()
                    })
                    .is_err()
            );
            assert!(!target.exists());
            fs::write("seatwise.d/desk.toml", settings).unwrap();
            reader.collect_with(&mut ui, 1, saved(), connect).unwrap();
            let report: Value = serde_json::from_slice(&fs::read(target).unwrap()).unwrap();
            assert_eq!(report["kind"], "okta_app_users");
            assert_eq!(report["as_of"], today().to_string());
            assert_eq!(report["total"], 1);
        });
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
                        .collect_with(&mut ui, count, Destination::File(path), || panic!(
                            "read credential"
                        ))
                        .is_err()
                );
            }
            reader
                .collect_with(
                    &mut ui,
                    2,
                    Destination::File(Path::new("missing/test.json")),
                    || panic!("read credential"),
                )
                .unwrap_err();
            reader
                .collect_with(&mut ui, 2, Destination::File(path), || {
                    fs::write("map.toml", format!("{MAP}\n")).unwrap();
                    connect()
                })
                .unwrap_err();
            assert!(!path.exists());
            fs::write("map.toml", MAP).unwrap();
            reader
                .collect_with(&mut ui, 2, Destination::File(path), || {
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
            reader
                .collect_with(&mut ui, 2, Destination::File(path), connect)
                .unwrap();
            assert!(
                reader
                    .collect_with(&mut ui, 2, Destination::File(path), || panic!(
                        "read credential"
                    ))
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
                &crate::cli::apps::profiles().unwrap(),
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
