use std::collections::HashSet;

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{db, task};

use crate::actions::drop_what_is_over;
use crate::graph::{Graph, Target};
use crate::models::{EntityType, MaintenanceWindow, Monitor, MonitorHour, MonitorStatus, Outage, SshKey};
use crate::sources::{Finding, Probe, Prober, explain_status};

const CONCURRENCY: usize = 20;

/// How long something has to fail before it's down, which takes three checks in a row.
const CONFIRM_AFTER_SECONDS: i64 = 100;

/// How long response times and outages are kept.
const KEEP_HOURS_DAYS: i64 = 90;
const KEEP_OUTAGES_DAYS: i64 = 365;

enum Verdict {
    Working { status: Option<u16>, response_ms: i32 },
    Failing { reason: String, since: Timestamp },
    Unclear,
}

struct Check<'a> {
    target: &'a Target<'a>,
    verdict: Verdict,
    certificate_expires_at: Option<Timestamp>,
}

/// Checks everything that is monitored once, and records what changed.
pub async fn check_monitors() -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    add_monitors().await?;

    let graph = Graph::load().await?;
    let mut targets = graph.targets();
    targets.retain(|target| !target.monitor.is_paused);

    let has_databases = targets.iter().any(|target| matches!(target.probe, Probe::Database(..)));
    let private_key = match has_databases {
        true => Some(SshKey::current().await?.decrypted()?),
        false => None,
    };
    let prober = Prober::new(private_key);
    let checks = task::map(&targets, CONCURRENCY, async |target| -> laravel::Result<_> {
        let finding = prober.check(&target.probe).await;

        Ok(Check {
            target,
            verdict: judge(target.monitor, finding, now),
            certificate_expires_at: prober.certificate_expiry(&target.probe),
        })
    })
    .await?;

    if checks.iter().any(Check::is_new_failure) && !prober.is_online().await {
        tracing::warn!("nothing was recorded, because this computer has no internet");

        return Ok(());
    }

    let windows = MaintenanceWindow::query()
        .filter(MaintenanceWindow::ends_at.gt(now - 24.hours()))
        .get()
        .await?;
    let fallen_places: HashSet<&str> = checks
        .iter()
        .filter(|check| check.is_confirmed(now))
        .filter_map(|check| check.target.place.as_deref())
        .collect();

    for check in &checks {
        // What fails along with its neighbors doesn't have to be confirmed on its own...
        let has_fallen_neighbor = check
            .target
            .place
            .as_deref()
            .is_some_and(|place| fallen_places.contains(place));

        let is_planned = match &check.verdict {
            Verdict::Failing { since, .. } => {
                graph.is_muted(&windows, &[graph.watched_by(check.target.monitor)], *since)
            }
            _ => false,
        };

        record(check, now, check.is_confirmed(now) || has_fallen_neighbor, is_planned).await?;
    }

    Ok(())
}

pub async fn forget_old_checks() -> laravel::Result<()> {
    let now = laravel::now();

    MonitorHour::query()
        .filter(MonitorHour::hour.lt((now.clone() - KEEP_HOURS_DAYS.days()).timestamp()))
        .delete()
        .await?;
    Outage::query()
        .filter(Outage::ended_at.lt((now - KEEP_OUTAGES_DAYS.days()).timestamp()))
        .delete()
        .await?;

    Ok(())
}

/// Gives every subdomain, server, and database that can be checked a monitor of its own.
pub async fn add_monitors() -> laravel::Result<()> {
    for entity in Graph::load().await?.unmonitored() {
        let id_of = |entity_type| (entity.entity_type == entity_type).then_some(entity.id);

        create!(Monitor {
            subdomain_id: id_of(EntityType::Subdomain),
            compute_node_id: id_of(EntityType::ComputeNode),
            data_store_id: id_of(EntityType::DataStore),
        })
        .await?;
    }

    Ok(())
}

fn judge(monitor: &Monitor, finding: Finding, now: Timestamp) -> Verdict {
    let reason = match finding {
        Finding::Answered(answer) => match answer.status {
            Some(status) if !monitor.accepts(status) => explain_status(status),
            status => {
                return Verdict::Working {
                    status,
                    response_ms: answer.response_ms,
                };
            }
        },
        Finding::Silent(reason) => reason,
        Finding::Unclear => return Verdict::Unclear,
    };

    Verdict::Failing {
        reason,
        since: monitor
            .failing_since
            .filter(|_| monitor.was_checked_recently(now) || monitor.status == MonitorStatus::Down)
            .unwrap_or(now),
    }
}

impl Check<'_> {
    fn is_new_failure(&self) -> bool {
        self.target.monitor.status == MonitorStatus::Up && matches!(self.verdict, Verdict::Failing { .. })
    }

    fn is_confirmed(&self, now: Timestamp) -> bool {
        self.is_new_failure()
            && matches!(&self.verdict, Verdict::Failing { since, .. } if *since + CONFIRM_AFTER_SECONDS.seconds() <= now)
    }
}

/// An outage that begins in a maintenance window is planned.
async fn record(check: &Check<'_>, now: Timestamp, is_down: bool, is_planned: bool) -> laravel::Result<()> {
    let mut monitor = check.target.monitor.clone();
    let certificate_expires_at = check.certificate_expires_at.or(monitor.certificate_expires_at);

    match &check.verdict {
        Verdict::Unclear => {}
        Verdict::Working { status, response_ms } => {
            let is_change = monitor.status != MonitorStatus::Up;
            let usual_status = status.filter(|status| *status >= 400);

            MonitorHour::count(monitor.id, now, Some(*response_ms)).await?;

            if monitor.status == MonitorStatus::Down {
                let ongoing = Outage::query()
                    .filter(Outage::monitor_id.eq(monitor.id))
                    .filter(Outage::ended_at.is_null());

                db::transaction(async move |_| {
                    update!(ongoing { ended_at: now }).await?;
                    drop_what_is_over().await
                })
                .await?;
            }

            update!(monitor {
                status: MonitorStatus::Up,
                usual_status,
                changed_at: if is_change { Some(now) } else { monitor.changed_at },
                checked_at: now,
                failing_since: None,
                failure: None,
                response_ms: *response_ms,
                certificate_expires_at,
            })
            .await?;
        }
        Verdict::Failing { reason, since } => {
            let is_change = monitor.status == MonitorStatus::Up && is_down;

            if monitor.status != MonitorStatus::Pending {
                MonitorHour::count(monitor.id, now, None).await?;
            }

            if is_change {
                let monitor_id = monitor.id;
                db::transaction(async move |_| {
                    create!(Outage {
                        monitor_id,
                        reason,
                        started_at: *since,
                        is_planned,
                    })
                    .await?;
                    drop_what_is_over().await
                })
                .await?;
            }

            update!(monitor {
                status: if is_change { MonitorStatus::Down } else { monitor.status },
                changed_at: if is_change { Some(*since) } else { monitor.changed_at },
                checked_at: now,
                failing_since: *since,
                failure: reason,
                response_ms: None,
                certificate_expires_at,
            })
            .await?;
        }
    }

    Ok(())
}
