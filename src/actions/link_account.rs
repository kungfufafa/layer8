use laravel::model::{create, update};
use laravel::validation::invalid;
use laravel::{crypt, lang};

use crate::graph::Graph;
use crate::models::{LinkedAccount, Source, SyncFailure};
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
            let is_elsewhere = access.address.is_some() && SyncFailure::from(&error) == SyncFailure::Unreachable;
            let field = if is_elsewhere { "address" } else { "token" };

            invalid!(field.to_string() => explain(&error, access.source));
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
    let mut names = read
        .domains
        .iter()
        .map(|domain| &domain.name)
        .chain(read.servers.iter().map(|server| &server.name))
        .peekable();

    names.peek().is_some()
        && names.all(|name| {
            known.domains.iter().any(|domain| domain.name == *name)
                || known.servers.iter().any(|server| server.name == *name)
        })
}

fn explain(error: &ObserveError, source: Source) -> String {
    let source = source.name();
    let failure = match error {
        ObserveError::NothingVisible => {
            return lang::get!(
                ":source accepted this token, but doesn't let it see anything. Check its permissions.",
                source = source
            );
        }
        // Cloudflare doesn't recognize a token that was cut off as one at all...
        ObserveError::Request(error) if error.response().is_some_and(|response| response.status() == 400) => {
            SyncFailure::Unauthorized
        }
        error => SyncFailure::from(error),
    };

    match failure {
        SyncFailure::Unauthorized => lang::get!(
            ":source refused this token. Check that it was copied completely and has the right permissions.",
            source = source
        ),
        SyncFailure::Unreachable => lang::get!(":source couldn't be reached. Try again later.", source = source),
        SyncFailure::Untrusted | SyncFailure::Unexpected => {
            lang::get!(":source gave an answer that couldn't be read.", source = source)
        }
    }
}
