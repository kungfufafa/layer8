use laravel::http::client;
use laravel::model::{create, update};
use laravel::validation::invalid;
use laravel::{crypt, lang};

use crate::graph::Graph;
use crate::models::{LinkedAccount, Source, SyncFailure};
use crate::sources::{self, Observation};

/// Links an account after reading it once, so that a wrong token is noticed right away.
pub async fn link_account(source: Source, name: &str, token: &str) -> laravel::Result<LinkedAccount> {
    let observation = read(source, token, None).await?;
    let provider_id = Graph::load()
        .await?
        .unlinked_provider(source, name)
        .map(|provider| provider.id);

    create!(LinkedAccount {
        source,
        name,
        token: crypt::encrypt_string(token)?,
        provider_id,
        observation,
        synced_at: laravel::now().timestamp(),
    })
    .await
}

pub async fn replace_token(account: &mut LinkedAccount, token: &str) -> laravel::Result<()> {
    let observation = read(account.source, token, Some(account.id)).await?;

    update!(account {
        token: crypt::encrypt_string(token)?,
        observation,
        synced_at: laravel::now().timestamp(),
        failure: None,
    })
    .await
}

async fn read(source: Source, token: &str, account_id: Option<u64>) -> laravel::Result<Observation> {
    let observation = match sources::observe(source, token).await {
        Ok(observation) => observation,
        Err(error) => {
            tracing::warn!(source = source.name(), %error, "an account couldn't be linked");
            invalid!(token => explain(&error, source));
        }
    };

    let accounts = LinkedAccount::query().get().await?;
    let is_same = |account: &&LinkedAccount| {
        account.source == source && Some(account.id) != account_id && covers(&account.observation, &observation)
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

fn explain(error: &client::Error, source: Source) -> String {
    let source = source.name();
    // Cloudflare doesn't recognize a token that was cut off as one at all...
    let failure = match error {
        client::Error::Status(response) if response.status() == 400 => SyncFailure::Unauthorized,
        error => SyncFailure::from(error),
    };

    match failure {
        SyncFailure::Unauthorized => lang::get!(
            ":source refused this token. Check that it was copied completely and has the right permissions.",
            source = source
        ),
        SyncFailure::Unreachable => lang::get!(":source couldn't be reached. Try again later.", source = source),
        SyncFailure::Unexpected => lang::get!(":source gave an answer that couldn't be read.", source = source),
    }
}
