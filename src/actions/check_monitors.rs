use std::collections::HashSet;

use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use laravel::{db, lang, task};

use crate::actions::drop_what_is_over;
use crate::graph::{Graph, Target, Windows};
use crate::models::{EntityType, Monitor, MonitorHour, MonitorStatus, Outage, SshKey};
use crate::sources::{Finding, Probe, Prober, explain_status};

const CONCURRENCY: usize = 20;

/// How long something has to fail before it's down, which takes three checks in a row.
const CONFIRM_AFTER_SECONDS: i64 = 100;

/// How long response times and outages are kept.
const KEEP_HOURS_DAYS: i64 = 90;
const KEEP_OUTAGES_DAYS: i64 = 365;

/// What came of checking a single monitor on demand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    Recorded,
    Paused,
    Changed,
    Unclear,
}

enum Verdict {
    Working { status: Option<u16>, response_ms: i32 },
    Failing { reason: String, since: Timestamp },
    Unclear,
}

struct Check<'a> {
    target: &'a Target<'a>,
    finding: Finding,
    certificate_expires_at: Option<Timestamp>,
}

/// Checks everything that is monitored once, and records what changed.
pub async fn check_monitors() -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    add_monitors().await?;

    let graph = Graph::load().await?;
    let mut targets = graph.targets();
    targets.retain(|target| !target.monitor.is_paused);

    let prober = prober_for(&targets).await?;
    let checks = task::map(&targets, CONCURRENCY, async |target| -> laravel::Result<_> {
        Ok(probe(&prober, target).await)
    })
    .await?;

    if checks
        .iter()
        .any(|check| check.verdict(now).is_new_failure(check.target.monitor))
        && !prober.is_online().await
    {
        tracing::warn!("nothing was recorded, because this computer has no internet");

        return Ok(());
    }

    let windows = Windows::ending_after(now - 24.hours()).await?;
    let fallen_places: HashSet<&str> = checks
        .iter()
        .filter(|check| check.verdict(now).is_confirmed(check.target.monitor, now))
        .filter_map(|check| check.target.place.as_deref())
        .collect();

    for check in &checks {
        // What fails along with its neighbors doesn't have to be confirmed on its own...
        let has_fallen_neighbor = check
            .target
            .place
            .as_deref()
            .is_some_and(|place| fallen_places.contains(place));

        record(check, &graph, &windows, now, has_fallen_neighbor).await?;
    }

    Ok(())
}

/// Checks one monitor now, as the schedule would, and returns what came of it. Alerts are left to
/// the schedule, which decides them from what is recorded here.
pub async fn check_monitor(monitor: &Monitor) -> laravel::Result<CheckOutcome> {
    if monitor.is_paused {
        invalid!(monitor => lang::get!("This check is paused. Resume it first."));
    }

    let now = laravel::now().timestamp();
    let graph = Graph::load().await?;
    let mut targets = graph.targets();
    targets.retain(|target| target.monitor.id == monitor.id);
    let Some(target) = targets.first() else {
        invalid!(monitor => lang::get!("There is nothing left to check here."));
    };
    if target.monitor.is_paused {
        invalid!(monitor => lang::get!("This check is paused. Resume it first."));
    }

    let prober = prober_for(&targets).await?;
    let check = probe(&prober, target).await;
    if matches!(check.verdict(now), Verdict::Failing { .. }) && !prober.is_online().await {
        return Ok(CheckOutcome::Unclear);
    }
    let windows = Windows::ending_after(now - 24.hours()).await?;

    record(&check, &graph, &windows, now, false).await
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

async fn prober_for(targets: &[Target<'_>]) -> laravel::Result<Prober> {
    let has_databases = targets.iter().any(|target| matches!(target.probe, Probe::Database(..)));
    let private_key = match has_databases {
        true => Some(SshKey::current().await?.decrypted()?),
        false => None,
    };

    Ok(Prober::new(private_key))
}

async fn probe<'a>(prober: &Prober, target: &'a Target<'a>) -> Check<'a> {
    Check {
        target,
        finding: prober.check(&target.probe).await,
        certificate_expires_at: prober.certificate_expiry(&target.probe),
    }
}

fn judge(monitor: &Monitor, finding: &Finding, now: Timestamp) -> Verdict {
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
        Finding::Silent(reason) => reason.clone(),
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
    fn verdict(&self, now: Timestamp) -> Verdict {
        judge(self.target.monitor, &self.finding, now)
    }
}

impl Verdict {
    fn is_new_failure(&self, monitor: &Monitor) -> bool {
        monitor.status == MonitorStatus::Up && matches!(self, Self::Failing { .. })
    }

    fn is_confirmed(&self, monitor: &Monitor, now: Timestamp) -> bool {
        self.is_new_failure(monitor)
            && matches!(self, Self::Failing { since, .. } if *since + CONFIRM_AFTER_SECONDS.seconds() <= now)
    }
}

/// Records what a check found and returns what came of it. The monitor is read again under a lock and
/// judged as it is then, so that two checks at once don't both begin or end an outage or double-count an
/// hour. What was paused, removed, or pointed elsewhere meanwhile keeps its state.
async fn record(
    check: &Check<'_>,
    graph: &Graph,
    windows: &Windows,
    now: Timestamp,
    has_fallen_neighbor: bool,
) -> laravel::Result<CheckOutcome> {
    let seen = check.target.monitor;

    db::transaction_with_attempts(3, async |_| {
        let current = Monitor::query()
            .filter(Monitor::id.eq(seen.id))
            .lock_for_update()
            .first()
            .await?;
        let Some(mut monitor) = current else {
            return Ok(CheckOutcome::Changed);
        };
        if monitor.is_paused {
            return Ok(CheckOutcome::Paused);
        }
        if monitor.address != seen.address {
            return Ok(CheckOutcome::Changed);
        }
        if monitor.checked_at.is_some_and(|checked_at| checked_at >= now) {
            return Ok(CheckOutcome::Recorded);
        }
        let certificate_expires_at = check.certificate_expires_at.or(monitor.certificate_expires_at);
        let verdict = judge(&monitor, &check.finding, now);
        let is_down = verdict.is_confirmed(&monitor, now) || has_fallen_neighbor;

        match verdict {
            Verdict::Unclear => return Ok(CheckOutcome::Unclear),
            Verdict::Working { status, response_ms } => {
                let is_change = monitor.status != MonitorStatus::Up;
                let usual_status = status.filter(|status| *status >= 400);

                MonitorHour::count(monitor.id, now, Some(response_ms)).await?;

                if monitor.status == MonitorStatus::Down {
                    let ongoing = Outage::query()
                        .filter(Outage::monitor_id.eq(monitor.id))
                        .filter(Outage::ended_at.is_null());

                    update!(ongoing { ended_at: now }).await?;
                    drop_what_is_over().await?;
                }

                update!(monitor {
                    status: MonitorStatus::Up,
                    usual_status,
                    changed_at: if is_change { Some(now) } else { monitor.changed_at },
                    checked_at: now,
                    failing_since: None,
                    failure: None,
                    response_ms,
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
                    create!(Outage {
                        monitor_id: monitor.id,
                        reason: &reason,
                        started_at: since,
                        // One that begins in a maintenance window is planned...
                        is_planned: graph.is_muted(windows, &[graph.watched_by(&monitor)], since),
                    })
                    .await?;
                    drop_what_is_over().await?;
                }

                update!(monitor {
                    status: if is_change { MonitorStatus::Down } else { monitor.status },
                    changed_at: if is_change { Some(since) } else { monitor.changed_at },
                    checked_at: now,
                    failing_since: since,
                    failure: reason,
                    response_ms: None,
                    certificate_expires_at,
                })
                .await?;
            }
        }

        Ok(CheckOutcome::Recorded)
    })
    .await
}
