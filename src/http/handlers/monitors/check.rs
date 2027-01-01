use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::{CheckOutcome, check_monitor};
use crate::http::inventory::toast;
use crate::models::Monitor;

pub async fn store(monitor: Monitor) -> laravel::Result<Redirect> {
    match check_monitor(&monitor).await? {
        CheckOutcome::Recorded => toast(&lang::get!("The check was completed.")),
        CheckOutcome::Paused => invalid!(monitor => lang::get!("This check is paused. Resume it first.")),
        CheckOutcome::Changed => invalid!(monitor => lang::get!("There is nothing left to check here.")),
        CheckOutcome::Unclear => {
            invalid!(monitor => lang::get!("Layer8 couldn't check this now, so nothing was recorded. Try again in a minute."))
        }
    }
}
