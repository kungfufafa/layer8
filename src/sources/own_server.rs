use std::net::IpAddr;

use laravel::http::client::{Client, Error, PendingRequest, Response};
use serde::de::DeserializeOwned;
use url::Url;

use crate::sources::dns::{A, resolve_if_any};
use crate::sources::{Access, ObserveError, is_public, retrying, retrying_later};
use crate::support::certificates::Trust;

/// A program that everyone runs at an address of their own, often with a certificate that no known
/// authority vouches for. Nothing is sent there before that certificate is trusted.
pub(super) struct OwnServer {
    trust: Trust,
    api: PendingRequest,
}

impl OwnServer {
    /// Asks questions, which can be repeated when one gets lost.
    pub(super) fn reading(access: &Access, sign_in: impl FnOnce(PendingRequest) -> PendingRequest) -> Self {
        Self::new(access, |request| retrying(sign_in(request)))
    }

    /// Makes changes, which are only sent again when they certainly weren't carried out.
    pub(super) fn writing(access: &Access, sign_in: impl FnOnce(PendingRequest) -> PendingRequest) -> Self {
        Self::new(access, |request| retrying_later(sign_in(request)))
    }

    fn new(access: &Access, prepare: impl FnOnce(PendingRequest) -> PendingRequest) -> Self {
        let trust = Trust::new(access.fingerprint.clone());
        let trusting = trust.clone();
        let api = Client::new()
            .configure_transport(move |transport| trusting.configure(transport))
            .base_url(access.address.clone().unwrap_or_default())
            .accept_json();

        Self {
            trust,
            api: prepare(api),
        }
    }

    pub(super) fn get<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> impl Future<Output = Result<T, ObserveError>> + Send + use<T> {
        read(self.trust.clone(), self.api.get(path).query(query.to_vec()))
    }

    /// Asks about one thing, whose name goes into the path in place of `{id}`.
    pub(super) fn get_one<T: DeserializeOwned>(
        &self,
        path: &str,
        id: &str,
    ) -> impl Future<Output = Result<T, ObserveError>> + Send + use<T> {
        read(self.trust.clone(), self.api.get(path).url_parameters([("id", id)]))
    }
}

async fn read<T: DeserializeOwned>(trust: Trust, request: PendingRequest) -> Result<T, ObserveError> {
    let answer: Result<Response, Error> = request.await;

    match answer {
        Ok(response) => Ok(response.json()?),
        Err(error) => Err(trust.refused().map_or_else(|| error.into(), ObserveError::Untrusted)),
    }
}

/// The public address that Layer8 finds a program at, which is also the one of its server or its router.
pub(super) async fn address_of(access: &Access) -> Option<String> {
    let host = host_of(access)?;

    if host.parse::<IpAddr>().is_ok() {
        return Some(host).filter(|address| is_public(address));
    }

    let addresses = resolve_if_any(&host, A).await.ok()?;

    addresses.into_iter().find(|address| is_public(address))
}

/// The name or address that a program is reached at.
pub(super) fn host_of(access: &Access) -> Option<String> {
    let url = Url::parse(access.address.as_deref()?).ok()?;

    Some(url.host_str()?.trim_matches(['[', ']']).to_owned())
}
