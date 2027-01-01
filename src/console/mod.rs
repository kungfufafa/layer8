mod back_up_database;
mod create_user;
mod doctor;
mod inspire;
mod install_rclone;
mod list_database_backups;
mod reencrypt_credentials;
mod reset_password;
mod reset_two_factor;
mod restore_database;

use laravel::prelude::*;
use laravel::schedule::{self, Schedule, Weekday};

use crate::actions::{
    check_mail, check_monitors, check_storages, check_zones, decide_alerts, forget_old_checks, look_after_transfers,
    refresh_inventory, send_overdue, start_due_backups, start_due_copies, start_due_self_backup,
    start_weekly_evaluations,
};
use crate::models::{Heartbeat, ImportDraft, Process};

// Being turned off in the middle of a task leaves its lock behind, which shouldn't stop it for a day...
#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("inspire").hourly();
    schedule
        .call(async || Heartbeat::record(Process::Scheduler).await)
        .name("heartbeat")
        .every_minute();
    schedule
        .call(refresh_inventory)
        .name("refresh-inventory")
        .hourly()
        .without_overlapping_for(55.minutes());
    schedule
        .call(start_due_backups)
        .name("start-due-backups")
        .every_minute()
        .without_overlapping_for(5.minutes());
    schedule
        .call(start_due_self_backup)
        .name("start-due-self-backup")
        .every_minute()
        .without_overlapping_for(5.minutes());
    schedule
        .call(start_due_copies)
        .name("start-due-copies")
        .every_minute()
        .without_overlapping_for(5.minutes());
    schedule
        .call(look_after_transfers)
        .name("look-after-transfers")
        .every_minute()
        .without_overlapping_for(5.minutes());
    schedule
        .call(check_storages)
        .name("check-storages")
        .hourly()
        .without_overlapping_for(55.minutes());
    schedule
        .call(watch)
        .name("watch")
        .every_minute()
        .without_overlapping_for(5.minutes());
    // A channel that doesn't answer holds up only this, and never the checks of the next minute...
    schedule
        .call(send_overdue)
        .name("send-overdue-alerts")
        .every_minute()
        .without_overlapping_for(5.minutes());
    schedule
        .call(async || check_mail().await.map(drop))
        .name("check-mail")
        .hourly()
        .without_overlapping_for(55.minutes());
    schedule
        .call(async || check_zones().await.map(drop))
        .name("check-zones")
        .hourly()
        .without_overlapping_for(55.minutes());
    // Early on Monday in Indonesia, before the week starts...
    schedule
        .call(start_weekly_evaluations)
        .name("evaluate-inventory")
        .weekly_on(Weekday::Monday, "00:00");
    schedule
        .call(ImportDraft::forget_old)
        .name("forget-old-import-drafts")
        .hourly();
    schedule.call(forget_old_checks).name("forget-old-checks").hourly();
}

async fn watch() -> laravel::Result<()> {
    check_monitors().await?;

    decide_alerts().await
}
