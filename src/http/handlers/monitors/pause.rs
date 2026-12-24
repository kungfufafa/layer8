use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;

use crate::http::inventory::toast;
use crate::models::Monitor;

pub async fn store(mut monitor: Monitor) -> laravel::Result<Redirect> {
    update!(monitor {
        is_paused: true,
        failing_since: None
    })
    .await?;

    toast(&lang::get!("The check was paused."))
}

pub async fn destroy(mut monitor: Monitor) -> laravel::Result<Redirect> {
    update!(monitor { is_paused: false }).await?;

    toast(&lang::get!("The check was resumed."))
}
