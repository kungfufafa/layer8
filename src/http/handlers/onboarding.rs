pub mod records;

use laravel::inertia::{self, Page, props};
use laravel::model::update;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::http::handlers::{home, monitors, syncs};
use crate::models::{Change, LinkedAccount, Role, SshKey, User};

/// How many of the things in an account are named, which is enough to recognize whose it is.
const NAMED: usize = 5;

/// Walks someone new through what comes first: whoever installed Layer8 through filling it, and everyone who
/// was added later through what they may do here.
pub async fn show(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let was_added = User::query().filter(User::id.lt(user.id)).exists().await?;

    if was_added || user.role != Role::Admin {
        return Ok(inertia::render("Onboarding/Joining", props! {}));
    }

    let graph = Graph::visible().await?;
    let mut contents = Vec::new();
    for account in &graph.accounts {
        contents.push(contents_of(account).await?);
    }

    Ok(inertia::render(
        "Onboarding/Installing",
        props! {
            "accounts" => syncs::accounts(&graph),
            contents,
            "connections" => &graph.connections,
            ssh_key => inertia::optional(SshKey::current),
            "channels" => monitors::channels().await?,
            "can_email" => laravel::config().mail.default != "log",
            "directory" => graph.directory(),
        },
    ))
}

/// Also for someone who skips it, since the first page shows what is left to do.
pub async fn store(Authenticated(mut user): Authenticated<User>) -> laravel::Result<Redirect> {
    if user.onboarded_at.is_none() {
        update!(user {
            onboarded_at: laravel::now().timestamp()
        })
        .await?;
    }

    Ok(redirect!(home::index))
}

/// What tells someone whether this is the account they meant, and whether the inventory has any of it already.
async fn contents_of(account: &LinkedAccount) -> laravel::Result<Value> {
    let observation = &account.observation;
    let servers = observation.servers.iter().map(|server| &server.name);
    let hosts = observation.hosts.iter().map(|host| &host.name);

    Ok(json!({
        "account_id": account.id,
        "domains": observation.domains.iter().map(|domain| &domain.name).take(NAMED).collect::<Vec<_>>(),
        "servers": servers.chain(hosts).take(NAMED).collect::<Vec<_>>(),
        "is_recorded": Change::query().filter(Change::source.eq(&account.name)).exists().await?,
    }))
}
