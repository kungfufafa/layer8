use std::collections::HashSet;

use laravel::http::client::Error;
use laravel::model::{create, update};
use laravel::validation::invalid;
use laravel::{crypt, lang};

use crate::graph::Graph;
use crate::models::{LinkedAccount, SyncFailure};
use crate::sources::{self, Access, Observation, ObserveError};

/// Links an account after reading it once, so that a wrong token is noticed right away.
pub async fn link_account(name: &str, access: &Access) -> laravel::Result<LinkedAccount> {
    let observation = read(access, None).await?;
    let provider_id = Graph::load()
        .await?
        .unlinked_provider(access.source, name)
        .map(|provider| provider.id);

    create!(LinkedAccount {
        source: access.source,
        name,
        token: crypt::encrypt_string(&access.token)?,
        address: access.address.clone(),
        fingerprint: access.fingerprint.clone(),
        provider_id,
        observation,
        synced_at: laravel::now().timestamp(),
    })
    .await
}

pub async fn change_access(account: &mut LinkedAccount, access: &Access) -> laravel::Result<()> {
    let observation = read(access, Some(account.id)).await?;

    update!(account {
        token: crypt::encrypt_string(&access.token)?,
        address: access.address.clone(),
        fingerprint: access.fingerprint.clone(),
        observation,
        synced_at: laravel::now().timestamp(),
        failure: None,
    })
    .await
}

async fn read(access: &Access, account_id: Option<u64>) -> laravel::Result<Observation> {
    let observation = match sources::observe(access).await {
        Ok(observation) => observation,
        // The form shows this fingerprint, and sends it back once someone has compared it...
        Err(ObserveError::Untrusted(fingerprint)) => invalid!(fingerprint => fingerprint),
        Err(error) => {
            tracing::warn!(source = access.source.name(), %error, "an account couldn't be linked");
            let (field, message) = explain(&error, access);

            invalid!(field.to_string() => message);
        }
    };

    let accounts = LinkedAccount::query().get().await?;
    let is_same = |account: &&LinkedAccount| {
        account.source == access.source
            && account.address == access.address
            && Some(account.id) != account_id
            && covers(&account.observation, &observation)
    };

    if let Some(account) = accounts.iter().find(is_same) {
        invalid!(token => lang::get!("This account is already linked as :name.", name = account.name));
    }

    Ok(observation)
}

/// Whether everything that was read is already known from another account.
fn covers(known: &Observation, read: &Observation) -> bool {
    let (known, read) = (contents(known), contents(read));

    !read.is_empty() && read.is_subset(&known)
}

/// What tells accounts at the same place apart. Two people can see different things there.
fn contents(observation: &Observation) -> HashSet<(&str, &str)> {
    let domains = observation.domains.iter().map(|domain| ("domain", &*domain.name));
    let servers = observation.servers.iter().map(|server| ("server", &*server.name));
    let hosts = observation.hosts.iter().map(|host| ("host", &*host.reference));
    // There is only one router at an address, whatever it's called by now...
    let gateway = observation.gateway.iter().map(|_| ("gateway", ""));

    domains.chain(servers).chain(hosts).chain(gateway).collect()
}

/// Says what is wrong, and with which field.
fn explain(error: &ObserveError, access: &Access) -> (&'static str, String) {
    let source = access.source.name();
    let is_own_address = access.address.is_some();
    let status = match error {
        ObserveError::Request(Error::Status(response)) => Some(response.status().as_u16()),
        _ => None,
    };
    let refused = || {
        lang::get!(
            ":source refused this token. Check that it was copied completely and has the right permissions.",
            source = source
        )
    };

    match (error, status) {
        (ObserveError::NotAllowed(reason), _) => (
            "token",
            lang::get!(":source refused this token: :reason", source = source, reason = reason),
        ),
        (ObserveError::NothingVisible, _) => (
            "token",
            lang::get!(
                ":source accepted this token, but doesn't let it see anything. Check its permissions.",
                source = source
            ),
        ),
        (ObserveError::Request(Error::Connection(_)), _) if is_own_address => (
            "address",
            lang::get!("Nothing answered at this address. Check it, and whether a firewall lets Layer8 through."),
        ),
        (_, Some(403)) if is_own_address => (
            "token",
            lang::get!(
                ":source refuses this login, or what is asked with it. Check its permissions, and from which addresses it may be used.",
                source = source
            ),
        ),
        (ObserveError::Request(Error::Decode(_)), _) | (_, Some(404)) if is_own_address => (
            "address",
            lang::get!(
                "Something answered at this address, but not like :source. Check the address, and whether its API is turned on.",
                source = source
            ),
        ),
        // Cloudflare doesn't recognize a token that was cut off as one at all...
        (_, Some(400)) => ("token", refused()),
        (error, _) => match SyncFailure::from(error) {
            SyncFailure::Unauthorized => ("token", refused()),
            SyncFailure::Unreachable => (
                if is_own_address { "address" } else { "token" },
                lang::get!(":source couldn't be reached. Try again later.", source = source),
            ),
            SyncFailure::Untrusted | SyncFailure::Unexpected => (
                "token",
                lang::get!(":source gave an answer that couldn't be read.", source = source),
            ),
        },
    }
}
