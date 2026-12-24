mod create_user;
mod inspire;

use laravel::prelude::*;
use laravel::schedule::{self, Schedule};

use crate::actions::{check_monitors, forget_old_checks, refresh_inventory, send_alerts, start_due_backups};

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("inspire").hourly();
    schedule
        .call(refresh_inventory)
        .name("refresh-inventory")
        .hourly()
        .without_overlapping();
    schedule
        .call(start_due_backups)
        .name("start-due-backups")
        .every_minute()
        .without_overlapping();
    // Being turned off in the middle of a check shouldn't stop them for a day...
    schedule
        .call(watch)
        .name("watch")
        .every_minute()
        .without_overlapping_for(5.minutes());
    schedule.call(forget_old_checks).name("forget-old-checks").hourly();
}

async fn watch() -> laravel::Result<()> {
    check_monitors().await?;

    send_alerts().await
}
