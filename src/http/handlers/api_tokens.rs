use std::collections::BTreeMap;

use laravel::db::{self, col};
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::http::shown::show_once;
use crate::models::{ApiToken, Change, ChangeAction, Client, Role, User};

#[laravel::input]
#[validate(authenticated)]
pub struct TokenInput {
    #[validate(required, max_length(100))]
    name: String,
    /// Left out for a token that doesn't end.
    #[validate(min_value(1), max_value(3650))]
    expires_in_days: Option<u32>,
    /// Left out for a token that reads every client its owner sees.
    #[validate(max_items(500))]
    clients: Option<Vec<ChosenClient>>,
}

/// Named like this, the access check lets someone with limits choose only a client they see.
#[laravel::input]
pub struct ChosenClient {
    #[validate(one_of(["client"]))]
    entity_type: String,
    #[validate(exists(Client::id), label = "client")]
    id: u64,
}

/// Everyone's own tokens, also those that someone else took back, and for an admin everyone's that still work.
pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let mut tokens = ApiToken::query().order_by(ApiToken::id.desc());
    if user.role != Role::Admin {
        tokens = tokens.filter(ApiToken::user_id.eq(user.id));
    }
    let tokens: Vec<ApiToken> = tokens
        .get()
        .await?
        .into_iter()
        .filter(|token| token.user_id == user.id || token.revoked_at.is_none())
        .collect();
    let owners: BTreeMap<u64, String> = User::query()
        .filter(User::id.is_in(tokens.iter().map(|token| token.user_id).collect::<Vec<_>>()))
        .get()
        .await?
        .into_iter()
        .map(|owner| (owner.id, owner.name))
        .collect();
    let chosen: Vec<(u64, u64)> = db::table("api_token_client")
        .filter(col("api_token_id").is_in(tokens.iter().map(|token| token.id).collect::<Vec<_>>()))
        .select(["api_token_id", "client_id"])
        .get()
        .await?;
    let named = |client: &Client| json!({ "id": client.id, "name": client.name });

    let tokens: Vec<Value> = tokens
        .iter()
        .map(|token| {
            let clients = (!token.sees_all_clients).then(|| {
                chosen
                    .iter()
                    .filter(|(id, _)| *id == token.id)
                    .filter_map(|(_, client)| graph.find::<Client>(*client))
                    .map(named)
                    .collect::<Vec<_>>()
            });

            json!({
                "id": token.id,
                "name": token.name,
                "owner": owners.get(&token.user_id),
                "is_own": token.user_id == user.id,
                "clients": clients,
                "expires_at": token.expires_at,
                "has_expired": token.has_expired(),
                "last_used_at": token.last_used_at,
                "created_at": token.created_at,
                "revoked_at": token.revoked_at,
                "revoked_by": token.revoked_by,
            })
        })
        .collect();

    Ok(inertia::render(
        "ApiTokens/Index",
        props! {
            tokens,
            "clients" => graph.clients.iter().map(named).collect::<Vec<_>>(),
            "directory" => graph.directory(),
        },
    ))
}

pub async fn store(
    Authenticated(user): Authenticated<User>,
    Valid(input): Valid<TokenInput>,
) -> laravel::Result<Response> {
    if input.clients.as_ref().is_some_and(Vec::is_empty) {
        invalid!(clients => lang::get!("Choose at least one client."));
    }
    let expires_at = input
        .expires_in_days
        .map(|days| laravel::now().timestamp() + (i64::from(days) * 24).hours());
    let clients: Option<Vec<u64>> = input
        .clients
        .map(|clients| clients.iter().map(|client| client.id).collect());

    let (token, value) = ApiToken::issue(&user, &input.name, expires_at, clients.as_deref()).await?;
    let summary = lang::get!("API token \":name\" was made.", name = token.name);
    Change::record_about(&user, ChangeAction::Create, summary).await?;

    Ok(show_once(json!({ "token": value })))
}

/// Its owner and any admin may take a token back. To anyone else it doesn't exist. One that an admin took back
/// stays in its owner's list with who did it, until the owner clears it.
pub async fn destroy(Authenticated(user): Authenticated<User>, mut api_token: ApiToken) -> laravel::Result<Redirect> {
    let is_own = api_token.user_id == user.id;
    laravel::abort_unless(is_own || user.role == Role::Admin, 404)?;
    if api_token.revoked_at.is_some() {
        laravel::abort_unless(is_own, 404)?;
        api_token.delete().await?;

        return toast(&lang::get!("The token left your list."));
    }
    let owner = User::find_or_fail(api_token.user_id).await?;
    let summary = lang::get!("API token \":name\" was taken back.", name = api_token.name);

    if is_own {
        api_token.delete().await?;
    } else {
        update!(api_token {
            revoked_at: laravel::now().timestamp(),
            revoked_by: user.name.clone(),
        })
        .await?;
    }
    Change::record_about(&owner, ChangeAction::Revoke, summary).await?;

    toast(&lang::get!(
        "The token was taken back. Nothing can read Layer8 with it anymore."
    ))
}
