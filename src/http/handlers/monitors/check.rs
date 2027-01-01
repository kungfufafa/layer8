use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::check_monitor;
use crate::http::inventory::toast;
use crate::models::Monitor;

pub async fn store(monitor: Monitor) -> laravel::Result<Redirect> {
    if !check_monitor(&monitor).await? {
        invalid!(monitor => lang::get!("Layer8 couldn't check this now, so nothing was recorded. Try again in a minute."));
    }

    toast(&lang::get!("The check was completed."))
}
