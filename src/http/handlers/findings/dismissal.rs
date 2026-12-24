use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;

use crate::http::inventory::toast;
use crate::models::Finding;

pub async fn store(mut finding: Finding) -> laravel::Result<Redirect> {
    update!(finding {
        dismissed_at: laravel::now().timestamp()
    })
    .await?;

    toast(&lang::get!(
        "The finding was dismissed. The AI won't bring it up again."
    ))
}

pub async fn destroy(mut finding: Finding) -> laravel::Result<Redirect> {
    update!(finding { dismissed_at: None }).await?;

    toast(&lang::get!("The finding is back on the list."))
}
