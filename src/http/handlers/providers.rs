use laravel::inertia::Page;
use laravel::model::{create, update};
use laravel::prelude::*;

use crate::actions::Details;
use crate::http::inventory::{self, DeleteOptions, Table};
use crate::models::{EntityType, Provider};
use crate::rules::WebAddress;
use crate::support::urls;

#[laravel::input(fills = Provider)]
#[validate(authenticated)]
pub struct ProviderInput {
    #[validate(max_length(255))]
    name: String,
    #[fill(skip)]
    #[serde(default)]
    #[validate(max_items(20), distinct, each(max_length(100), alpha_dash))]
    kinds: Vec<String>,
    #[validate(max_length(255))]
    account_label: Option<String>,
    #[fill(skip)]
    #[validate(max_length(2000), WebAddress)]
    manage_url: Option<String>,
    #[transform(lowercase)]
    #[validate(max_length(255))]
    ns_hint: Option<String>,
    #[validate(max_length(1000))]
    access_how: Option<String>,
    #[fill(skip)]
    details: Details,
}

pub async fn index(Query(table): Query<Table>, request: Request) -> laravel::Result<Page> {
    inventory::page(EntityType::Provider, table, &request).await
}

pub async fn store(Valid(input): Valid<ProviderInput>) -> laravel::Result<Redirect> {
    inventory::created(&input.details, async {
        create!(Provider {
            category: "provider",
            kind: input.kinds.first().map_or("", String::as_str),
            kinds: input.kinds.join(","),
            manage_url: input.manage_url.as_deref().and_then(urls::clean),
            ..&input
        })
        .await
    })
    .await
}

pub async fn update(mut provider: Provider, Valid(input): Valid<ProviderInput>) -> laravel::Result<Redirect> {
    inventory::updated((&provider).into(), &input.details, async {
        update!(provider {
            category: "provider",
            kind: input.kinds.first().map_or("", String::as_str),
            kinds: input.kinds.join(","),
            manage_url: input.manage_url.as_deref().and_then(urls::clean),
            ..&input
        })
        .await
    })
    .await
}

pub async fn destroy(provider: Provider, Query(options): Query<DeleteOptions>) -> laravel::Result<Redirect> {
    inventory::deleted(&provider, options).await
}
