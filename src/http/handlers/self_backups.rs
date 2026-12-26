use laravel::lang;
use laravel::prelude::*;
use laravel::validation::invalid;

use crate::actions::start_self_backup;
use crate::http::inventory::toast;
use crate::models::SelfBackupPlan;

/// Backs Layer8 up right now, whatever the schedule says.
pub async fn store() -> laravel::Result<Redirect> {
    let Some(plan) = SelfBackupPlan::current().await? else {
        invalid!(backup => lang::get!("Set when Layer8 is backed up first."));
    };

    if !start_self_backup(plan.backup_destination_id).await? {
        invalid!(backup => lang::get!("A backup of Layer8 is running already."));
    }

    toast(&lang::get!("The backup was started."))
}
