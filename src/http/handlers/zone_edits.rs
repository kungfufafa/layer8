pub mod reversal;

use laravel::prelude::*;

use crate::actions::{ZoneWish, edit_zone};
use crate::graph::ZoneIssue;
use crate::http::inventory::toast;
use crate::models::Domain;

#[laravel::input]
#[validate(authenticated)]
pub struct ZoneEditInput {
    #[validate(exists(Domain::id))]
    domain_id: u64,
    #[validate(max_length(100))]
    mailbox: Option<String>,
    #[serde(default)]
    fixes: Vec<ZoneIssue>,
    #[serde(default)]
    remove: Vec<String>,
}

pub async fn store(Valid(input): Valid<ZoneEditInput>) -> laravel::Result<Redirect> {
    let domain = Domain::find_or_fail(input.domain_id).await?;
    let wish = ZoneWish {
        mailbox: input.mailbox,
        fixes: input.fixes,
        remove: input.remove,
    };

    toast(&Box::pin(edit_zone(&domain, &wish)).await?)
}
