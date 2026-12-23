mod create_user;
mod inspire;

use laravel::schedule::{self, Schedule};

use crate::actions::{read_servers, start_due_backups, sync_accounts};

#[schedule::tasks]
fn schedule(schedule: &mut Schedule) {
    schedule.command("inspire").hourly();
    schedule
        .call(sync_accounts)
        .name("sync-accounts")
        .hourly()
        .without_overlapping();
    schedule
        .call(read_servers)
        .name("read-servers")
        .hourly()
        .without_overlapping();
    schedule
        .call(start_due_backups)
        .name("start-due-backups")
        .every_minute()
        .without_overlapping();
}
