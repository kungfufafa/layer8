use laravel::lang;
use laravel::prelude::*;

use crate::actions::apply_differences;
use crate::http::inventory::toast;

#[laravel::input]
#[validate(authenticated)]
pub struct DifferencesInput {
    #[validate(min_items(1), max_items(5000), each(max_length(3000)))]
    pub keys: Vec<String>,
}

pub async fn store(Valid(input): Valid<DifferencesInput>) -> laravel::Result<Redirect> {
    let applied = apply_differences(&input.keys).await?;

    toast(&lang::get!(
        ":count differences were applied.",
        count = applied.to_string()
    ))
}
