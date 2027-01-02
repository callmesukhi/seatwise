//! People identifiers.

use std::fmt;
use std::str::FromStr;

use thiserror::Error;

pub(crate) fn nonzero_uuid(id: &str) -> bool {
    id.len() == 36
        && id != "00000000-0000-0000-0000-000000000000"
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

pub(crate) fn lowercase_uuid(id: &str) -> bool {
    nonzero_uuid(id) && !id.bytes().any(|b| b.is_ascii_uppercase())
}

/// A person's email address, as it appears in Figma's People CSV.
///
/// Addresses are trimmed and lowercased so that comparisons (for example against
/// `policies.protected_users`) are case-insensitive. A protection rule must never
/// be bypassed because of letter case.
///
/// Validation is intentionally basic: it rejects values that are clearly not an
/// address, not every address that would bounce.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct UserEmail(String);

/// Returned when text is not a usable email address.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("invalid email address `{input}`: {reason}")]
pub struct InvalidEmail {
    input: String,
    reason: &'static str,
}

impl UserEmail {
    /// Validates and normalizes an email address.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidEmail`] if the value is empty, contains whitespace, or is
    /// not of the form `local@domain.tld`.
    pub fn parse(input: &str) -> Result<Self, InvalidEmail> {
        let invalid = |reason| InvalidEmail {
            input: input.to_owned(),
            reason,
        };
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(invalid("address is empty"));
        }
        if trimmed.chars().any(char::is_whitespace) {
            return Err(invalid("address contains whitespace"));
        }
        let Some((local, domain)) = trimmed.split_once('@') else {
            return Err(invalid("address has no `@`"));
        };
        if local.is_empty() || domain.contains('@') {
            return Err(invalid(
                "address must have exactly one `@` after a non-empty name",
            ));
        }
        let domain_ok = domain.contains('.')
            && !domain.starts_with('.')
            && !domain.ends_with('.')
            && !domain.contains("..");
        if !domain_ok {
            return Err(invalid("domain is not valid"));
        }
        Ok(Self(trimmed.to_lowercase()))
    }

    /// The normalized address.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for UserEmail {
    type Err = InvalidEmail;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for UserEmail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_case_and_whitespace() {
        let email = UserEmail::parse("  Ada.Lovelace@Example.COM ").unwrap();
        assert_eq!(email.as_str(), "ada.lovelace@example.com");
        assert_eq!(email, UserEmail::parse("ada.lovelace@example.com").unwrap());
    }

    #[test]
    fn rejects_values_that_are_not_addresses() {
        for input in [
            "",
            "   ",
            "ada",
            "@example.com",
            "ada@",
            "ada@example",
            "ada@@example.com",
            "ada@exa mple.com",
            "ada@.example.com",
            "ada@example.com.",
            "ada@example..com",
        ] {
            assert!(
                UserEmail::parse(input).is_err(),
                "{input:?} must be rejected"
            );
        }
    }
}
