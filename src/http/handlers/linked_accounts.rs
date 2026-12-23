use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;

use crate::actions::{link_account, replace_token};
use crate::http::inventory::toast;
use crate::models::{LinkedAccount, Source};

#[laravel::input]
#[validate(authenticated)]
pub struct NewAccountInput {
    source: Source,
    #[validate(max_length(100), unique(LinkedAccount::name), label = "name")]
    name: String,
    #[validate(max_length(1000), label = "token")]
    token: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct AccountInput {
    #[validate(max_length(100), unique(LinkedAccount::name, ignore = route), label = "name")]
    name: String,
    /// Left out to keep the current one.
    #[validate(max_length(1000), label = "token")]
    token: Option<String>,
}

pub async fn store(Valid(input): Valid<NewAccountInput>) -> laravel::Result<Redirect> {
    let account = link_account(input.source, &input.name, &input.token).await?;

    toast(&lang::get!(":name was linked.", name = account.name))
}

pub async fn update(mut linked_account: LinkedAccount, Valid(input): Valid<AccountInput>) -> laravel::Result<Redirect> {
    if let Some(token) = &input.token {
        replace_token(&mut linked_account, token).await?;
    }

    update!(linked_account { name: &input.name }).await?;

    toast(&lang::get!(":name was updated.", name = linked_account.name))
}

pub async fn destroy(linked_account: LinkedAccount) -> laravel::Result<Redirect> {
    let name = linked_account.name.clone();
    linked_account.delete().await?;

    toast(&lang::get!(":name was unlinked.", name = name))
}
