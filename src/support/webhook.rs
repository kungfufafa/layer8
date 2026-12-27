//! Posts alerts as JSON to an address that people choose, such as n8n next to Layer8, signed with their secret.

use hmac::{Hmac, KeyInit, Mac};
use laravel::http::client::{self, Error, reqwest};
use laravel::lang;
use laravel::prelude::*;
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use url::Url;

/// How long an address may take to answer, so that a slow one can't hold up the alerts behind it.
const TIMEOUT_SECONDS: i64 = 10;

/// Where a webhook posts to, with the secret that signs what it sends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Webhook {
    pub url: String,
    pub secret: Option<String>,
}

#[derive(Clone, Debug, PartialEq, thiserror::Error)]
pub enum WebhookError {
    #[error("the address answered with status {0}")]
    Status(u16),
    #[error("the address took too long to answer")]
    Slow,
    #[error("the address couldn't be reached")]
    Unreachable,
}

impl Webhook {
    /// Posts a body, and only tells whether it was taken: the answer itself is neither read nor kept, and a
    /// redirect is an answer like any other.
    pub async fn post(&self, event: &str, delivery: &str, body: String) -> Result<(), WebhookError> {
        let timestamp = laravel::now().timestamp().as_second().to_string();
        let mut request = client::post(&self.url)
            .redact_url()
            .configure_transport(|transport| transport.redirect(reqwest::redirect::Policy::none()))
            .header("user-agent", "Layer8")
            .header("x-layer8-event", event)
            .header("x-layer8-delivery", delivery)
            .header("x-layer8-timestamp", timestamp.as_str())
            .timeout(TIMEOUT_SECONDS.seconds());

        if let Some(secret) = &self.secret {
            request = request.header("x-layer8-signature", signature(secret, &timestamp, body.as_bytes()));
        }

        match request.body(body, "application/json").stream().await {
            Ok(response) if response.successful() => Ok(()),
            Ok(response) => Err(WebhookError::Status(response.status().as_u16())),
            Err(Error::Connection(error)) if error.is_timeout() => Err(WebhookError::Slow),
            Err(error) => {
                tracing::warn!(%error, "a webhook couldn't be reached");

                Err(WebhookError::Unreachable)
            }
        }
    }
}

/// HMAC-SHA256 with the secret over the time, a dot, and the body, so that an old body can't be sent again
/// as a new one.
pub fn signature(secret: &str, timestamp: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes a key of any length");
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);

    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    format!("sha256={hex}")
}

/// An address that a webhook may post to: only `http` and `https`, with a host.
pub fn parse(address: &str) -> Option<Url> {
    let url = Url::parse(address.trim()).ok()?;

    (matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|host| !host.is_empty())).then_some(url)
}

/// The address as people may see it, without the path, the query, or a login, which often hold a key.
pub fn shown(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();

    match url.port() {
        Some(port) => format!("{}://{host}:{port}", url.scheme()),
        None => format!("{}://{host}", url.scheme()),
    }
}

impl WebhookError {
    /// Says what went wrong, in words that don't repeat what the address answered.
    pub fn explain(&self) -> String {
        match self {
            Self::Status(status) if (300..400).contains(status) => lang::get!(
                "The address redirects elsewhere (status :status), which Layer8 doesn't follow. Enter the address it leads to.",
                status = status
            ),
            Self::Status(status) => lang::get!("The address answered with status :status.", status = status),
            Self::Slow => lang::get!(
                "The address didn't answer within :seconds seconds.",
                seconds = TIMEOUT_SECONDS
            ),
            Self::Unreachable => lang::get!("The address couldn't be reached."),
        }
    }
}
