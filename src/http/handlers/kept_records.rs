use laravel::lang;
use laravel::model::create;
use laravel::prelude::*;

use crate::http::handlers::applied_differences::DifferencesInput;
use crate::http::inventory::toast;
use crate::models::IgnoredDifference;

/// Remembers that DNS records have to stay, although they look like they aren't used anymore.
pub async fn store(Valid(input): Valid<DifferencesInput>) -> laravel::Result<Redirect> {
    for key in &input.keys {
        IgnoredDifference::first_or_create(IgnoredDifference::key.eq(key), create!(IgnoredDifference { .. })).await?;
    }

    toast(&lang::get!("This stays as it is."))
}

pub async fn destroy(Params(id): Params<u64>) -> laravel::Result<Redirect> {
    IgnoredDifference::find_or_fail(id).await?.delete().await?;

    toast(&lang::get!("This is checked again."))
}
