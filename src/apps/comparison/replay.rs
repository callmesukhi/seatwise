//! Bind a reference for upgrades or the entire comparison for exact replay.

use std::collections::BTreeMap;

use jiff::civil::Date;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{
    CATALOG_VERSION, ConnectorComparison, ConnectorInput, Profile, ReaderCoverage, SourceKind,
    collector, graph, schema,
};

/// Two offline exports from one frozen source. Keep the trusted side independent.
pub enum ConnectorExports<'a> {
    /// A file-based `app compare-connector` comparison.
    Files {
        /// Import key, `api`, `native-to-api`, `signals-v1-to-v2`, `microsoft-usage` or `bound-flat`.
        format: &'a str,
        /// Continuous report coverage in days. Omit for `api` and `bound-flat`.
        period: Option<u32>,
        /// Common licensing JSON, only for `microsoft-usage`.
        licenses: Option<&'a [u8]>,
        /// Exact bytes of the independently checked export.
        reference: &'a [u8],
        /// Exact bytes produced by the connector under evaluation.
        candidate: &'a [u8],
    },
    /// Complete grant folders keyed by layout name without the `.csv` suffix.
    Directory {
        /// All configured reference layouts, including supplements.
        reference: &'a BTreeMap<&'a str, Vec<u8>>,
        /// Independently produced candidate layouts.
        candidate: &'a BTreeMap<&'a str, Vec<u8>>,
    },
}

/// Aggregate evidence for a repeatable comparison, not vendor certification.
#[derive(Debug)]
pub struct ConnectorReplay {
    /// Result of comparing the two normalized exports, including protected assignments.
    pub comparison: ConnectorComparison,
    /// SHA-256 binding the frozen inputs and interpretation, excluding the candidate.
    pub reference_pin: String,
    /// Whether the caller required a previously reviewed reference pin.
    pub reference_checked: bool,
    /// SHA-256 of the candidate file or the named directory set.
    pub candidate_sha256: String,
    /// UTC snapshot date, not an individual activity date.
    pub as_of: Date,
    /// Report coverage, absent for grants and saved-reader pairs.
    pub period: Option<u32>,
}

impl ConnectorReplay {
    /// The opt-in `connector_comparison` v2 JSON, without paths or subscription identifiers.
    pub fn json(&self) -> Value {
        let mut result = self.comparison.json();
        result["version"] = json!(2);
        result["seatwise_version"] = json!(env!("CARGO_PKG_VERSION"));
        result["as_of"] = json!(self.as_of.to_string());
        result["period"] = json!(self.period);
        result["reference_pin"] = json!(self.reference_pin);
        result["reference_checked"] = json!(self.reference_checked);
        result["candidate_sha256"] = json!(self.candidate_sha256);
        result
    }
}

/// A frozen comparison, including the candidate and the observed result.
/// A reproduced difference is still a difference; check `replay.comparison.matches()`.
#[derive(Debug)]
pub struct ConnectorEvidence {
    /// The reference pin, candidate digest and normalized comparison.
    pub replay: ConnectorReplay,
    /// Included for both reader formats, even when every date is unknown.
    pub reader_coverage: Option<ReaderCoverage>,
    /// SHA-256 of the reference pin, candidate digest and aggregate findings.
    pub comparison_pin: String,
    /// Whether this comparison reproduced a separately supplied pin.
    pub comparison_checked: bool,
}

impl ConnectorEvidence {
    /// The opt-in `connector_comparison` v4 JSON, including applicable reader counts.
    pub fn json(&self) -> Value {
        let mut result = self.replay.json();
        result["version"] = json!(4);
        result["comparison_pin"] = json!(self.comparison_pin);
        result["comparison_checked"] = json!(self.comparison_checked);
        if let Some(coverage) = self.reader_coverage {
            result["reader_coverage"] = json!(coverage);
        }
        result
    }
}

fn digest(bytes: &[u8]) -> String {
    crate::hex_digest(Sha256::digest(bytes))
}

fn invalid_pin(pin: &str) -> bool {
    pin.len() != 64 || !pin.bytes().all(|b| b.is_ascii_hexdigit())
}

fn directory_digest(files: &BTreeMap<&str, Vec<u8>>) -> Result<String, &'static str> {
    let hashes: BTreeMap<_, _> = files
        .iter()
        .map(|(&key, bytes)| (key, digest(bytes)))
        .collect();
    let encoded = serde_json::to_vec(&("seatwise-connector-directory-v1", hashes))
        .map_err(|_| "cannot encode directory comparison inputs")?;
    Ok(digest(&encoded))
}

impl ConnectorExports<'_> {
    pub(crate) fn evidence(
        &self,
        profile: &Profile,
        roster: &[u8],
        date: Date,
        expected_reference: Option<&str>,
        expected_comparison: Option<&str>,
    ) -> Result<ConnectorEvidence, &'static str> {
        if expected_comparison.is_some_and(invalid_pin) {
            return Err("provide the full reviewed comparison SHA-256");
        }
        let (replay, reader_coverage) = self.replay(profile, roster, date, expected_reference)?;
        // Bind findings independently of display flags and capture vs check mode.
        let mut evidence = json!([
            "seatwise-connector-comparison-v1",
            replay.reference_pin,
            replay.candidate_sha256,
            replay.comparison.json(),
            reader_coverage,
        ]);
        evidence.sort_all_objects();
        let comparison_pin = digest(
            &serde_json::to_vec(&evidence)
                .map_err(|_| "cannot encode connector comparison evidence")?,
        );
        if expected_comparison.is_some_and(|pin| !comparison_pin.eq_ignore_ascii_case(pin)) {
            return Err(
                "connector comparison changed; check the original inputs, candidate and findings",
            );
        }
        Ok(ConnectorEvidence {
            replay,
            reader_coverage,
            comparison_pin,
            comparison_checked: expected_comparison.is_some(),
        })
    }

    pub(crate) fn compare(
        &self,
        profile: &Profile,
        roster: &[u8],
        date: Date,
    ) -> Result<(ConnectorComparison, Option<ReaderCoverage>), &'static str> {
        let (format, period, licenses, reference, candidate) = match *self {
            Self::Directory {
                reference,
                candidate,
            } => {
                return profile
                    .compare_directory(roster, reference, candidate, date)
                    .map(|result| (result, None));
            }
            Self::Files {
                format,
                period,
                licenses,
                reference,
                candidate,
            } => (format, period, licenses, reference, candidate),
        };
        if licenses.is_some() != (format == graph::SUITE_USAGE) {
            return Err("use --licenses only with --format microsoft-usage");
        }
        let api = format == SourceKind::Api.key();
        if (api || format == schema::BOUND_FLAT.key) && period.is_some() {
            return Err("omit --period for grants and saved reader comparisons");
        }
        let report_period = || period.ok_or("provide --period for report comparisons");
        if api || format == ConnectorComparison::NATIVE_TO_API {
            let native_period = if api { None } else { Some(report_period()?) };
            let (comparison, coverage) = profile.compare_reader_with_coverage(
                roster,
                reference,
                candidate,
                date,
                native_period,
            )?;
            return Ok((comparison, Some(coverage)));
        }
        if format == schema::BOUND_FLAT.key {
            let comparison = profile.compare_connector(
                ConnectorInput::BoundFlat,
                roster,
                reference,
                candidate,
                date,
            )?;
            return Ok((comparison, None));
        }
        let period = report_period()?;
        let comparison = if let Some(licenses) = licenses {
            profile.compare_microsoft_usage(
                roster,
                licenses,
                [reference, candidate],
                date,
                period,
            )?
        } else if format == collector::UPGRADE {
            profile.compare_collector_upgrade(roster, reference, candidate, date, period)?
        } else {
            let kind = profile
                .sources()?
                .into_iter()
                .map(|s| s.kind)
                .find(|kind| kind.key() == format)
                .ok_or("choose a compatible connector format for this profile")?;
            profile.compare_connector(
                ConnectorInput::Report { kind, period },
                roster,
                reference,
                candidate,
                date,
            )?
        };
        Ok((comparison, None))
    }

    pub(crate) fn replay(
        &self,
        profile: &Profile,
        roster: &[u8],
        date: Date,
        expected: Option<&str>,
    ) -> Result<(ConnectorReplay, Option<ReaderCoverage>), &'static str> {
        if date > crate::people::today() {
            return Err("use a non-future export date");
        }
        if expected.is_some_and(invalid_pin) {
            return Err("provide the full reviewed reference SHA-256");
        }
        let (format, period, licenses, reference_sha256, candidate_sha256) = match *self {
            Self::Files {
                format,
                period,
                licenses,
                reference,
                candidate,
            } => (
                format,
                period,
                licenses.map(digest),
                digest(reference),
                digest(candidate),
            ),
            Self::Directory {
                reference,
                candidate,
            } => (
                schema::DIRECTORY,
                None,
                None,
                directory_digest(reference)?,
                directory_digest(candidate)?,
            ),
        };
        // Bind comparison settings, not paths, prices or the profile's usual delivery date.
        let account = match &profile.salesforce_domain {
            Some(domain) => json!([profile.account, domain]),
            None => json!(profile.account),
        };
        let context = serde_json::to_vec(&(
            "seatwise-connector-reference-v1",
            env!("CARGO_PKG_VERSION"),
            CATALOG_VERSION,
            (
                profile.version,
                &profile.application,
                &profile.workspace,
                account,
            ),
            &profile.policy,
            profile
                .grant_inputs()
                .iter()
                .map(|i| i.key)
                .collect::<Vec<_>>(),
            &profile.required_by,
            profile.direct_check.as_ref().map(|check| &check.map_sha256),
            profile.group_check.as_ref().map(|check| &check.map_sha256),
            format,
            date.to_string(),
            period,
            digest(roster),
            licenses,
            reference_sha256,
        ))
        .map_err(|_| "cannot encode connector comparison settings")?;
        let reference_pin = digest(&context);
        if expected.is_some_and(|pin| !reference_pin.eq_ignore_ascii_case(pin)) {
            return Err("connector reference changed; recheck the frozen inputs and policy");
        }
        let (comparison, coverage) = self.compare(profile, roster, date)?;
        let replay = ConnectorReplay {
            comparison,
            reference_pin,
            reference_checked: expected.is_some(),
            candidate_sha256,
            as_of: date,
            period,
        };
        Ok((replay, coverage))
    }
}
