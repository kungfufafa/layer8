use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::{apply_safe_differences, change_access, check_zones_at, link_account};
use crate::http::inventory::toast;
use crate::models::{LinkedAccount, Source};
use crate::sources::Access;
use crate::support::urls;

#[laravel::input]
#[validate(authenticated)]
pub struct NewAccountInput {
    source: Source,
    #[validate(max_length(100), unique(LinkedAccount::name), label = "name")]
    name: String,
    #[validate(max_length(5000), label = "token")]
    token: String,
    #[validate(max_length(255), label = "address")]
    address: Option<String>,
    #[validate(max_length(100))]
    fingerprint: Option<String>,
    /// Leaves the inventory as it is, for someone who wants to see first what was read. The next sync records it.
    #[serde(default)]
    review: bool,
}

#[laravel::input]
#[validate(authenticated)]
pub struct AccountInput {
    #[validate(max_length(100), unique(LinkedAccount::name, ignore = route), label = "name")]
    name: String,
    /// Left out to keep the current one.
    #[validate(max_length(5000), label = "token")]
    token: Option<String>,
    #[validate(max_length(255), label = "address")]
    address: Option<String>,
    #[validate(max_length(100))]
    fingerprint: Option<String>,
}

pub async fn store(Valid(input): Valid<NewAccountInput>) -> laravel::Result<Redirect> {
    let address = address_of(input.source, input.address.as_deref())?;

    if address.is_none() && input.source.usual_port().is_some() {
        invalid!(address => lang::get!("The :attribute field is required.", attribute = lang::get!("address")));
    }

    let access = Access {
        source: input.source,
        token: input.token,
        address,
        fingerprint: input.fingerprint,
    };
    let account = link_account(&input.name, &access).await?;

    if !input.review {
        Box::pin(apply_safe_differences()).await?;
        check_zones_at(&account).await?;
    }

    toast(&lang::get!(":name was linked.", name = account.name))
}

pub async fn update(mut linked_account: LinkedAccount, Valid(input): Valid<AccountInput>) -> laravel::Result<Redirect> {
    let address = match address_of(linked_account.source, input.address.as_deref())? {
        Some(address) => Some(address),
        None => linked_account.address.clone(),
    };

    // Otherwise the token would be sent to a place that whoever gave it doesn't know about...
    if address != linked_account.address && input.token.is_none() {
        invalid!(token => lang::get!("Enter the token again to use it at another address."));
    }

    if input.token.is_some() || input.fingerprint.is_some() || linked_account.failure.is_some() {
        let current = linked_account.access().ok();
        let Some(token) = input.token.or_else(|| Some(current.as_ref()?.token.clone())) else {
            invalid!(token => lang::get!("The :attribute field is required.", attribute = lang::get!("token")));
        };
        let access = Access {
            source: linked_account.source,
            token,
            address,
            fingerprint: input.fingerprint.or_else(|| current?.fingerprint),
        };
        change_access(&mut linked_account, &access).await?;
    }

    update!(linked_account { name: &input.name }).await?;

    toast(&lang::get!(":name was updated.", name = linked_account.name))
}

pub async fn destroy(linked_account: LinkedAccount) -> laravel::Result<Redirect> {
    let name = linked_account.name.clone();
    linked_account.delete().await?;

    toast(&lang::get!(":name was unlinked.", name = name))
}

fn address_of(source: Source, address: Option<&str>) -> laravel::Result<Option<String>> {
    let Some(port) = source.usual_port() else {
        return Ok(None);
    };
    let Some(address) = address else { return Ok(None) };

    match urls::secure_origin(address, port) {
        Some(origin) => Ok(Some(origin)),
        None => {
            let example = format!("https://192.0.2.10:{port}");
            invalid!(address => lang::get!("Enter an address such as :example.", example = example))
        }
    }
}
