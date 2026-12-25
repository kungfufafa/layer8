mod create_user;
mod inspire;
mod reset_two_factor;

use laravel::prelude::*;
use laravel::schedule::{self, Schedule, Weekday};

use crate::actions::{
    check_mail, check_monitors, check_zones, forget_old_checks, refresh_inventory, send_alerts, start_due_backups,
    start_weekly_evaluations,
};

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
    schedule
        .call(async || check_mail().await.map(drop))
        .name("check-mail")
        .hourly()
        .without_overlapping();
    schedule
        .call(async || check_zones().await.map(drop))
        .name("check-zones")
        .hourly()
        .without_overlapping();
    // Early on Monday in Indonesia, before the week starts...
    schedule
        .call(start_weekly_evaluations)
        .name("evaluate-inventory")
        .weekly_on(Weekday::Monday, "00:00");
    schedule.call(forget_old_checks).name("forget-old-checks").hourly();
}

async fn watch() -> laravel::Result<()> {
    check_monitors().await?;

    send_alerts().await
}
