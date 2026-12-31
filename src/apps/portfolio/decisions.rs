//! Private review sheets for external reviewers. No inventory, credentials or
//! authority to change access. The originating operator must recheck the result
//! against the exact audit and fresh sources before using any selection.

use serde::{Deserialize, Serialize};

use crate::apps::{
    evidence::{Action, Owner},
    valid_key,
};

const KIND: &str = "manual_review_decisions";
const INVALID: &str = "invalid decision sheet";
pub(crate) const MAX_SIZE: usize = 64 * 1024 * 1024;

/// A recorded business decision, not authorization or an execution result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    /// Leave this assignment unchanged while awaiting review.
    Pending,
    /// Retain this assignment.
    Declined,
    /// Include a proposed change that preserves application access.
    Accepted,
    /// Include separately reviewed access loss. Still requires explicit acknowledgement.
    AcceptedAccessLoss,
}

/// The fields a reviewer must match to independently supplied evidence.
#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    /// Local profile key, not an account identifier.
    pub profile: String,
    /// Original logical CSV record, counting the header as 1.
    pub record: usize,
    /// Source license key.
    pub license: String,
    /// Proposed operation on this application only.
    pub action: Action,
    /// Destination key for a downgrade, null otherwise.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub target: Option<String>,
    /// Responsible management system.
    pub owner: Owner,
    /// Whether this action may remove access to the application.
    pub access_loss_review: bool,
}

impl Movement {
    fn key(&self) -> (&str, usize) {
        (&self.profile, self.record)
    }

    fn validate(&self, decision: Decision, reference: Option<&str>) -> Result<(), &'static str> {
        if !valid_key(&self.profile)
            || self.record < 2
            || !valid_key(&self.license)
            || matches!(self.action, Action::Keep | Action::Review)
            || self.owner == Owner::Hybrid
            || self.action.access_risk() != self.access_loss_review
            || (self.action == Action::Downgrade) != self.target.is_some()
            || self
                .target
                .as_ref()
                .is_some_and(|t| !valid_key(t) || *t == self.license)
        {
            return Err(INVALID);
        }
        if decision == Decision::Pending {
            return reference
                .is_none()
                .then_some(())
                .ok_or("pending decisions require a null reference");
        }
        if !reference.is_some_and(valid_key) {
            return Err(
                "use a private reference key such as review-42 for each completed decision",
            );
        }
        if decision != Decision::Declined
            && (decision == Decision::AcceptedAccessLoss) != self.access_loss_review
        {
            return Err(
                "use accepted_access_loss only for separately reviewed access loss; use accepted for other proposals",
            );
        }
        Ok(())
    }
}

/// A proposal and its externally recorded disposition.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    /// Original proposal. Do not match by position alone.
    pub proposal: Movement,
    /// Pending until an external review is recorded.
    pub decision: Decision,
    /// Opaque local key for the external decision. Never a name, email or URL.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub reference: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    kind: String,
    version: u8,
    audit_sha256: String,
    items: Vec<Item>,
}

/// A minimized `manual_review_decisions` v1 document. Record numbers can
/// identify people with the original roster. The format has no signature.
#[derive(Serialize)]
#[serde(transparent)]
pub struct DecisionSheet(Document);

impl DecisionSheet {
    /// Check the file format, item order, references and access-loss flags.
    /// This cannot establish the origin, completeness or freshness of the audit.
    pub fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        if bytes.len() > MAX_SIZE {
            return Err("decision sheet exceeds 64 MiB");
        }
        let doc: Document = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        if doc.kind != KIND
            || doc.version != 1
            || doc.audit_sha256.len() != 64
            || !doc
                .audit_sha256
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            || doc.items.is_empty()
        {
            return Err(INVALID);
        }
        // Serde also accepts positional structs and {"accepted":null} for
        // unit variants. Only named objects with explicit strings are valid here.
        let raw: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| INVALID)?;
        for item in raw["items"].as_array().ok_or(INVALID)? {
            if !item["decision"].is_string()
                || !item["proposal"]["action"].is_string()
                || !item["proposal"]["owner"].is_string()
            {
                return Err(INVALID);
            }
        }
        let mut previous = None;
        for item in &doc.items {
            let key = item.proposal.key();
            if previous.is_some_and(|prev| prev >= key) {
                return Err("expected unique decision items in profile and record order");
            }
            previous = Some(key);
            item.proposal
                .validate(item.decision, item.reference.as_deref())?;
        }
        Ok(Self(doc))
    }

    /// Lowercase SHA-256 of the exact original portfolio file. Compare this
    /// with the expected value from an independent trusted source.
    pub fn audit_sha256(&self) -> &str {
        &self.0.audit_sha256
    }

    /// All proposals in profile and original CSV record order.
    pub fn items(&self) -> &[Item] {
        &self.0.items
    }

    /// Narrow a pending template to one profile without disclosing any other
    /// proposals. The audit digest still identifies the complete portfolio.
    pub fn into_profile(mut self, profile: &str) -> Result<Self, &'static str> {
        self.0.items.retain(|i| i.proposal.profile == profile);
        if self.0.items.is_empty() || self.0.items.iter().any(|i| i.decision != Decision::Pending) {
            return Err("expected a profile with proposals awaiting review");
        }
        Ok(self)
    }

    /// Copy a complete single-profile response into the operator's sheet.
    /// Supply the independently expected profile, not one inferred from the
    /// response. Never overwrite a completed decision or apply a partial match.
    /// The caller must verify the response's provenance and recheck the audit.
    pub fn merge_profile(&mut self, profile: &str, response: Self) -> Result<(), &'static str> {
        let rows = &mut self.0.items;
        let start = rows.partition_point(|i| i.proposal.profile.as_str() < profile);
        let end = rows.partition_point(|i| i.proposal.profile.as_str() <= profile);
        let original = &mut rows[start..end];
        if self.0.audit_sha256 != response.0.audit_sha256
            || original.len() != response.0.items.len()
            || original
                .iter()
                .zip(response.items())
                .any(|(a, b)| a.decision != Decision::Pending || a.proposal != b.proposal)
        {
            return Err(
                "expected one complete response for the pending profile and original audit",
            );
        }
        for (item, returned) in original.iter_mut().zip(response.0.items) {
            *item = returned;
        }
        Ok(())
    }

    /// Record one decision by profile and original record. Supply a private
    /// key such as `review-42` for completed decisions and `None` for pending.
    /// Invalid edits leave the original item unchanged.
    pub fn record(
        &mut self,
        profile: &str,
        record: usize,
        decision: Decision,
        reference: Option<&str>,
    ) -> Result<(), &'static str> {
        let index = self
            .0
            .items
            .binary_search_by(|item| item.proposal.key().cmp(&(profile, record)))
            .map_err(|_| "no such proposal in this decision sheet")?;
        let item = &mut self.0.items[index];
        item.proposal.validate(decision, reference)?;
        item.decision = decision;
        item.reference = reference.map(str::to_owned);
        Ok(())
    }

    /// Return private JSON for the originating operator to recheck with
    /// `review --all --from AUDIT --decisions SHEET --preview`. No files are written.
    pub fn to_json(&self) -> Result<Vec<u8>, &'static str> {
        let bytes = serde_json::to_vec(self).map_err(|_| INVALID)?;
        if bytes.len() > MAX_SIZE {
            return Err("decision sheet exceeds 64 MiB");
        }
        Ok(bytes)
    }

    #[cfg(feature = "cli")]
    pub(crate) fn pending(audit_sha256: String, items: Vec<Item>) -> Self {
        Self(Document {
            kind: KIND.into(),
            version: 1,
            audit_sha256,
            items,
        })
    }
}
