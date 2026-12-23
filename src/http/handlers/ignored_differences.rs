use laravel::lang;
use laravel::model::create;
use laravel::prelude::*;

use crate::http::handlers::applied_differences::DifferencesInput;
use crate::http::inventory::toast;
use crate::models::IgnoredDifference;

pub async fn store(Valid(input): Valid<DifferencesInput>) -> laravel::Result<Redirect> {
    for key in &input.keys {
        IgnoredDifference::first_or_create(IgnoredDifference::key.eq(key), create!(IgnoredDifference { .. })).await?;
    }

    toast(&lang::get!(
        ":count differences are ignored.",
        count = input.keys.len().to_string()
    ))
}

pub async fn destroy(ignored: IgnoredDifference) -> laravel::Result<Redirect> {
    ignored.delete().await?;

    toast(&lang::get!("This difference is shown again."))
}
