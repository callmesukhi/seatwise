//! Shared transport policy for authenticated provider requests.

use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use ureq::http::{HeaderValue, Response};
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
use ureq::{Agent, Body};
use zeroize::Zeroizing;

pub(crate) use crate::receipts::WriteFailure;

pub(crate) fn agent() -> Agent {
    Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .new_agent()
}

pub(crate) fn valid_token(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|b| b.is_ascii_graphic())
}

pub(crate) fn api_key(token: &str) -> Option<HeaderValue> {
    if !valid_token(token) {
        return None;
    }
    let mut header = HeaderValue::from_str(token).ok()?;
    header.set_sensitive(true);
    Some(header)
}

pub(crate) fn authorization(scheme: &str, token: &str) -> Option<HeaderValue> {
    if !valid_token(token) {
        return None;
    }
    let value = Zeroizing::new(format!("{scheme} {token}"));
    let mut header = HeaderValue::from_bytes(value.as_bytes()).ok()?;
    header.set_sensitive(true);
    Some(header)
}

// A provider's raw transport or JSON errors can contain credentials or personal data.
pub(crate) struct InvalidResponse;

// With #[serde(default)], a missing field is allowed but explicit null isn't.
pub(crate) fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

pub(crate) fn json_bytes(mut response: Response<Body>) -> Result<Vec<u8>, InvalidResponse> {
    response
        .body_mut()
        .with_config()
        .limit(10 * 1024 * 1024)
        .read_to_vec()
        .map_err(|_| InvalidResponse)
}

pub(crate) fn read_json<T: DeserializeOwned>(
    response: Response<Body>,
) -> Result<T, InvalidResponse> {
    let data = json_bytes(response)?;
    serde_json::from_slice(&data).map_err(|_| InvalidResponse)
}

pub(crate) const READ_ATTEMPTS: usize = 4;

pub(crate) fn pause(attempt: usize) {
    if attempt > 0 && !cfg!(test) {
        std::thread::sleep(Duration::from_secs(2));
    }
}
