use laravel::prelude::*;

use crate::actions::publish_difference;
use crate::http::inventory::toast_of;

#[laravel::input]
#[validate(authenticated)]
pub struct PublishedDifferenceInput {
    #[validate(max_length(3000))]
    key: String,
}

pub async fn store(Valid(input): Valid<PublishedDifferenceInput>) -> laravel::Result<Redirect> {
    let change = publish_difference(&input.key).await?;

    toast_of(change).await
}
