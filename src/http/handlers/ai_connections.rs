use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::{DatabaseRules, Rule, Rules, invalid};
use laravel::{crypt, lang};
use serde_json::{Map, Value, json};

use crate::ai::{AiAccess, Refusal, default_model};
use crate::http::inventory::toast;
use crate::models::{AiConnection, AiProvider};
use crate::support::urls;

#[laravel::input]
#[validate(authenticated, rules = Self::rules)]
pub struct ConnectionInput {
    #[validate(max_length(100), label = "name")]
    name: String,
    provider: AiProvider,
    #[validate(max_length(255), label = "address")]
    base_url: Option<String>,
    #[validate(max_length(200), label = "model")]
    model: String,
    /// Left out to keep the current one.
    #[validate(max_length(1000), label = "API key")]
    api_key: Option<String>,
    runs_weekly: bool,
}

pub async fn store(Valid(input): Valid<ConnectionInput>) -> laravel::Result<Redirect> {
    let access = input.access(None)?;
    access.check().await.or_else(reject)?;

    let connection = create!(AiConnection {
        name: &input.name,
        provider: access.provider,
        base_url: access.base_url.as_deref(),
        model: &access.model,
        api_key: encrypted(&access)?,
        runs_weekly: input.runs_weekly,
    })
    .await?;

    toast(&lang::get!(":name was linked.", name = connection.name))
}

pub async fn update(
    mut ai_connection: AiConnection,
    Valid(input): Valid<ConnectionInput>,
) -> laravel::Result<Redirect> {
    let access = input.access(Some(&ai_connection))?;
    let is_changed = input.api_key.is_some()
        || access.provider != ai_connection.provider
        || access.base_url != ai_connection.base_url
        || access.model != ai_connection.model;

    if is_changed {
        access.check().await.or_else(reject)?;
        update!(ai_connection {
            provider: access.provider,
            base_url: access.base_url.as_deref(),
            model: &access.model,
            api_key: encrypted(&access)?,
        })
        .await?;
    }

    update!(ai_connection {
        name: &input.name,
        runs_weekly: input.runs_weekly,
    })
    .await?;

    toast(&lang::get!(":name was updated.", name = ai_connection.name))
}

pub async fn destroy(ai_connection: AiConnection) -> laravel::Result<Redirect> {
    let name = ai_connection.name.clone();
    ai_connection.delete().await?;

    toast(&lang::get!(":name was unlinked.", name = name))
}

impl ConnectionInput {
    async fn rules(&self, request: &Request, rules: Rules) -> laravel::Result<Rules> {
        let unique = Rule::unique(AiConnection::name);

        Ok(rules.field(
            "name",
            [if request.route_is(update) {
                unique.ignore_route::<AiConnection>("ai_connection")
            } else {
                unique
            }],
        ))
    }

    fn access(&self, current: Option<&AiConnection>) -> laravel::Result<AiAccess> {
        access_to(
            self.provider,
            self.base_url.as_deref(),
            &self.model,
            self.api_key.as_deref(),
            current,
        )
    }
}

/// The connections as the pages show them, which only learn whether there is a key.
pub(super) async fn connections() -> laravel::Result<Vec<Value>> {
    let connections = AiConnection::query().order_by(AiConnection::name).get().await?;
    let connections = connections.iter().map(|connection| {
        json!({
            "id": connection.id,
            "name": connection.name,
            "provider": connection.provider,
            "base_url": connection.base_url,
            "model": connection.model,
            "has_key": connection.api_key.is_some(),
            "runs_weekly": connection.runs_weekly,
        })
    });

    Ok(connections.collect())
}

/// The model that is filled in for each provider at first.
pub(super) fn default_models() -> Map<String, Value> {
    AiProvider::VARIANTS
        .iter()
        .filter_map(|provider| Some((json!(provider).as_str()?.to_owned(), json!(default_model(*provider)?))))
        .collect()
}

/// What was entered, together with the key that a connection has already.
pub(super) fn access_to(
    provider: AiProvider,
    base_url: Option<&str>,
    model: &str,
    api_key: Option<&str>,
    current: Option<&AiConnection>,
) -> laravel::Result<AiAccess> {
    let base_url = match (provider, base_url.map(urls::api_base)) {
        (AiProvider::Anthropic | AiProvider::Gemini, _) => None,
        (AiProvider::OpenAiCompatible, Some(Some(address))) => Some(address),
        (AiProvider::OpenAiCompatible, None) => {
            invalid!(base_url => lang::get!("The :attribute field is required.", attribute = lang::get!("address")))
        }
        (AiProvider::OpenAiCompatible, Some(None)) => invalid!(base_url => lang::get!(
            "Enter an address such as https://api.openai.com/v1. Without https it has to be on your own network."
        )),
    };
    let current = current.filter(|connection| connection.api_key.is_some());
    let is_elsewhere =
        current.is_some_and(|connection| connection.provider != provider || connection.base_url != base_url);

    // Otherwise the key would be sent to a place that whoever gave it doesn't know about...
    if is_elsewhere && api_key.is_none() {
        invalid!(api_key => lang::get!("Enter the API key again to use it at another address."));
    }

    let api_key = match (api_key, current) {
        (Some(key), _) => Some(key.to_owned()),
        (None, Some(connection)) => connection.access()?.api_key,
        (None, None) => None,
    };

    if api_key.is_none() && provider != AiProvider::OpenAiCompatible {
        invalid!(api_key => lang::get!("The :attribute field is required.", attribute = lang::get!("API key")));
    }

    Ok(AiAccess {
        provider,
        base_url,
        model: model.to_owned(),
        api_key,
    })
}

/// Shows what's wrong at the field that it's about.
pub(super) fn reject<T>(refusal: Refusal) -> laravel::Result<T> {
    invalid!(refusal.field().to_string() => refusal.explain());
}

fn encrypted(access: &AiAccess) -> laravel::Result<Option<String>> {
    access.api_key.as_deref().map(crypt::encrypt_string).transpose()
}
