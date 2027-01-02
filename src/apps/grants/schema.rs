//! Offline inputs for assignment connectors. These are normalized Seatwise
//! columns, not vendor export layouts or permission to change a grant.
//! Each CSV stream, including observation evidence, is limited to 64 MiB.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;

use serde::Serialize;

use super::{FlatSource, GrantKind, Owner, Source};
use crate::apps::Profile;

/// Independent of the application catalog. The CSVs have no version column.
pub const FORMAT: &str = "grants-v1";

/// Connector comparison layout for assignments, memberships and configured supplements.
pub const DIRECTORY: &str = "directory";

/// A canonical header for a single UTF-8 CSV. Input column order may vary.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Input {
    /// Name used by `seatwise app grant-formats --template`.
    pub key: &'static str,
    /// Required columns, each present exactly once.
    pub columns: &'static [&'static str],
    /// Whether the reader strips surrounding whitespace from all fields.
    pub trim: bool,
}

impl Input {
    pub(in crate::apps) fn reader(
        self,
        data: impl Read,
    ) -> Result<csv::Reader<impl Read>, &'static str> {
        let mut csv = csv::ReaderBuilder::new()
            .trim(if self.trim {
                csv::Trim::All
            } else {
                csv::Trim::None
            })
            .from_reader(crate::artifact::evidence_reader(data));
        let headers = csv.headers().map_err(|_| "cannot read grant CSV header")?;
        if headers.len() != self.columns.len()
            || self
                .columns
                .iter()
                .any(|&name| !headers.iter().any(|h| h == name))
        {
            return Err("invalid grants-v1 CSV header; include each required column exactly once");
        }
        Ok(csv)
    }
}

/// All assignments, including the effects of shared grants on other applications.
pub const FLAT: Input = Input {
    key: "flat",
    trim: true,
    columns: &[
        "as_of",
        "application",
        "workspace",
        "email",
        "license",
        "owner",
        "kind",
        "authority_id",
        "grant_id",
    ],
};

/// Flat effects bound to the vendor account and immutable application user.
/// This is a separate layout: ordinary flat exports cannot satisfy it.
pub const BOUND_FLAT: Input = Input {
    key: "bound-flat",
    trim: false,
    columns: &[
        "as_of",
        "application",
        "workspace",
        "account",
        "user_id",
        "email",
        "license",
        "owner",
        "kind",
        "authority_id",
        "grant_id",
    ],
};

/// Populated directory grants and their application bindings.
pub const ASSIGNMENTS: Input = Input {
    key: "assignments",
    trim: false,
    columns: &[
        "as_of",
        "authority_id",
        "grant_id",
        "owner",
        "kind",
        "application",
        "workspace",
        "license",
    ],
};

/// Effective membership for every directory grant, including inherited members.
pub const MEMBERSHIPS: Input = Input {
    key: "memberships",
    trim: false,
    columns: &[
        "as_of",
        "authority_id",
        "grant_id",
        "user_id",
        "email",
        "inherited",
    ],
};

/// Direct child-to-parent edges for nested directory groups.
pub const GROUP_LINKS: Input = Input {
    key: "group-links",
    trim: false,
    columns: &["as_of", "authority_id", "child_group_id", "parent_group_id"],
};

/// Independent, application-specific impact checks, never approvals.
pub const ACCESS_CHECKS: Input = Input {
    key: "access-checks",
    trim: false,
    columns: &[
        "as_of",
        "application",
        "workspace",
        "account",
        "user_id",
        "email",
        "license",
        "owner",
        "action",
        "releases_license",
        "data_preserved",
        "ownership_resolved",
        "restorable",
        "reactivation_prevented",
        "isolated",
    ],
};

/// Independently observed application state before or after work, not an IdP response.
pub const OBSERVATIONS: Input = Input {
    key: "observations",
    trim: false,
    columns: &[
        "application",
        "workspace",
        "account",
        "as_of",
        "user_id",
        "email",
        "license",
        "assigned",
        "access_active",
        "admin",
    ],
};

/// Discoverable input files for this format.
pub const FILES: &[Input] = &[
    FLAT,
    ASSIGNMENTS,
    MEMBERSHIPS,
    GROUP_LINKS,
    ACCESS_CHECKS,
    OBSERVATIONS,
    BOUND_FLAT,
];

impl FlatSource {
    fn input(&self) -> (Input, &Path) {
        match self {
            Self::Legacy(path) => (FLAT, path),
            Self::Bound { bound } => (BOUND_FLAT, bound),
        }
    }
}

impl Source {
    pub(crate) fn inputs(&self) -> Vec<(Input, &Path)> {
        match self {
            Self::Flat(flat) => vec![flat.input()],
            Self::Directory {
                assignments,
                memberships,
                group_links,
                flat,
            } => {
                let mut files = vec![
                    (ASSIGNMENTS, assignments.as_path()),
                    (MEMBERSHIPS, memberships.as_path()),
                ];
                if let Some(path) = group_links {
                    files.push((GROUP_LINKS, path));
                }
                if let Some(flat) = flat {
                    files.push(flat.input());
                }
                files
            }
        }
    }
}

impl Profile {
    pub(crate) fn grant_inputs(&self) -> Vec<Input> {
        let mut files: Vec<_> = self
            .grants
            .iter()
            .flat_map(Source::inputs)
            .map(|(input, _)| input)
            .collect();
        if self.access_checks.is_some() {
            files.push(ACCESS_CHECKS);
        }
        files
    }
}

/// Authorities accepted in separate directory exports.
pub const DIRECTORY_OWNERS: &[Owner] = &[
    Owner::Okta,
    Owner::Entra,
    Owner::PingOne,
    Owner::Google,
    Owner::OneLogin,
    Owner::JumpCloud,
    Owner::Keycloak,
    Owner::Idp,
];

/// Kinds accepted in directory assignments. Dynamic grants always require review.
pub const DIRECTORY_KINDS: &[GrantKind] =
    &[GrantKind::Direct, GrantKind::Group, GrantKind::Dynamic];

/// Flat grants that never establish an actionable route.
pub const INDIRECT: &[GrantKind] = &[GrantKind::Dynamic, GrantKind::Inherited];

/// The `assignment_inputs` v1 document printed by `app grant-formats --json`.
/// Routes describe compatible evidence, not authority to change a grant.
pub fn formats_json() -> serde_json::Value {
    let routes: BTreeMap<_, _> = DIRECTORY_OWNERS
        .iter()
        .copied()
        .chain([Owner::Direct, Owner::DirectScim, Owner::Middleware])
        .map(|owner| (owner, flat_routes(owner)))
        .collect();
    serde_json::json!({
        "kind": "assignment_inputs", "version": 1, "format": FORMAT,
        "files": FILES, "directory_owners": DIRECTORY_OWNERS,
        "directory_kinds": DIRECTORY_KINDS, "flat_routes": routes, "indirect": INDIRECT,
    })
}

/// Potential manual routes for flat grants. A compatible pair still needs
/// identity, dependency, scope, activity and policy checks.
pub fn flat_routes(owner: Owner) -> &'static [GrantKind] {
    match owner {
        Owner::Direct | Owner::DirectScim => &[GrantKind::Direct],
        Owner::Middleware => &[GrantKind::Middleware],
        directory if DIRECTORY_OWNERS.contains(&directory) => {
            &[GrantKind::Direct, GrantKind::Group, GrantKind::Attribute]
        }
        _ => &[],
    }
}
