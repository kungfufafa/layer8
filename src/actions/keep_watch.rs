use crate::actions::send_alerts;
use crate::models::{Heartbeat, Process};

/// Shows that a process runs, and tells people about a scheduler that doesn't, which can't do that itself.
pub async fn keep_watch(process: Process) -> laravel::Result<()> {
    Heartbeat::record(process).await?;
    let heartbeats = Heartbeat::query().get().await?;

    if Process::stopped(&heartbeats).contains(&Process::Scheduler) {
        send_alerts().await?;
    }

    Ok(())
}
