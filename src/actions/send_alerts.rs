use std::collections::BTreeMap;

use laravel::lang;
use laravel::model::{row, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde_json::Value;

use crate::graph::{Graph, ProblemCode, Severity, Target};
use crate::models::{
    Alert, AlertKind, Announcement, Monitor, MonitorStatus, NotificationChannel, Outage, Subscription, SyncFailure,
    format_time,
};
use crate::support::telegram::TelegramError;

/// After this long, nobody needs to hear anymore that something came back.
const RECENT_HOURS: i64 = 24;

/// Tells every channel what went down, came back, is about to expire, or is otherwise wrong until
/// someone solves it. What couldn't be sent to any of them is tried again the next time.
pub async fn send_alerts() -> laravel::Result<()> {
    let channels = NotificationChannel::query()
        .filter(NotificationChannel::is_paused.eq(false))
        .order_by(NotificationChannel::id)
        .get()
        .await?;

    if channels.is_empty() {
        return Ok(());
    }

    let graph = Graph::load().await?;
    let mut targets = graph.targets();
    targets.retain(|target| !target.monitor.is_paused);

    let fallen = Outage::query()
        .filter(Outage::ended_at.is_null())
        .filter(Outage::is_announced.eq(false))
        .order_by(Outage::id)
        .get()
        .await?;

    for group in group(&targets, fallen) {
        if deliver(&channels, &group.alert(AlertKind::Down, &targets)).await? {
            update!(Outage::query().filter(Outage::id.is_in(group.ids())) { is_announced: true }).await?;
        }
    }

    let recovered = Outage::query()
        .filter(Outage::ended_at.gt((laravel::now() - RECENT_HOURS.hours()).timestamp()))
        .filter(Outage::is_announced.eq(true))
        .filter(Outage::is_end_announced.eq(false))
        .order_by(Outage::id)
        .get()
        .await?;

    for group in group(&targets, recovered) {
        if deliver(&channels, &group.alert(AlertKind::Up, &targets)).await? {
            update!(Outage::query().filter(Outage::id.is_in(group.ids())) { is_end_announced: true }).await?;
        }
    }

    warn_about_certificates(&channels, &targets).await?;

    warn_about_problems(&channels, &graph).await
}

/// Outages that belong together, because they're on the same server.
struct Group<'a> {
    members: Vec<(&'a Target<'a>, Outage)>,
}

fn group<'a>(targets: &'a [Target<'a>], outages: Vec<Outage>) -> Vec<Group<'a>> {
    let mut groups: BTreeMap<(Option<&str>, u64), Group> = BTreeMap::new();

    for outage in outages {
        let Some(target) = targets.iter().find(|target| target.monitor.id == outage.monitor_id) else {
            continue;
        };
        let key = match target.place.as_deref() {
            Some(place) => (Some(place), 0),
            None => (None, target.monitor.id),
        };
        let group = groups.entry(key).or_insert_with(|| Group { members: Vec::new() });
        group.members.push((target, outage));
    }

    groups.into_values().collect()
}

impl Group<'_> {
    fn ids(&self) -> Vec<u64> {
        self.members.iter().map(|(_, outage)| outage.id).collect()
    }

    fn alert(&self, kind: AlertKind, targets: &[Target<'_>]) -> Alert {
        let place = self.members[0].0.place.clone();
        let mut names: Vec<String> = Vec::new();
        let mut reasons: Vec<&str> = Vec::new();

        for (target, outage) in &self.members {
            if !names.contains(&target.name) {
                names.push(target.name.clone());
            }

            if !reasons.contains(&outage.reason.as_str()) {
                reasons.push(&outage.reason);
            }
        }

        let mut neighbors = targets
            .iter()
            .filter(|target| target.place == place && target.monitor.status != MonitorStatus::Pending);
        let is_everything = neighbors.all(|neighbor| {
            self.members
                .iter()
                .any(|(target, _)| target.monitor.id == neighbor.monitor.id)
        });
        let count = names.len();
        let name = match &place {
            Some(place) if count > 1 && is_everything => {
                lang::get!(":place, with everything on it (:count)", place = place, count = count)
            }
            Some(place) if count > 1 => lang::get!(":count services on :place", count = count, place = place),
            _ => names[0].clone(),
        };

        Alert {
            kind,
            name,
            reason: reasons.join(" "),
            items: if count > 1 { names } else { Vec::new() },
            place,
            since: self.members.iter().map(|(_, outage)| outage.started_at).min(),
            until: self.members.iter().filter_map(|(_, outage)| outage.ended_at).max(),
            link: "/monitors",
        }
    }
}

async fn warn_about_certificates(channels: &[NotificationChannel], targets: &[Target<'_>]) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let mut expiring: Vec<(&Target, Timestamp)> = targets
        .iter()
        .filter_map(|target| Some((target, target.monitor.expiring_certificate(now)?)))
        .filter(|(target, expiry)| target.monitor.certificate_announced != Some(*expiry))
        .collect();
    expiring.sort_by_key(|(_, expiry)| *expiry);

    let Some((first, _)) = expiring.first() else {
        return Ok(());
    };
    // Every channel has its own time zone, but a certificate's date only differs by hours...
    let describe = |expiry: &Timestamp| -> laravel::Result<String> {
        let days = expiry.duration_since(now).as_secs() / 86400;
        let time = format_time(&expiry.in_tz(&channels[0].timezone)?);

        Ok(if days < 0 || *expiry <= now {
            lang::get!("Expired on :time.", time = time)
        } else {
            lang::get!("Expires on :time, :days days from now.", time = time, days = days)
        })
    };
    let is_alone = expiring.len() == 1;
    let alert = Alert {
        kind: AlertKind::Certificate,
        name: if is_alone {
            first.name.clone()
        } else {
            lang::get!(":count addresses", count = expiring.len())
        },
        reason: if is_alone {
            describe(&expiring[0].1)?
        } else {
            String::new()
        },
        items: if is_alone {
            Vec::new()
        } else {
            expiring
                .iter()
                .map(|(target, expiry)| Ok(format!("{}: {}", target.name, describe(expiry)?)))
                .collect::<laravel::Result<_>>()?
        },
        place: first.place.clone().filter(|_| is_alone),
        since: None,
        until: None,
        link: "/monitors",
    };

    if deliver(channels, &alert).await? {
        for (target, expiry) in expiring {
            update!(Monitor::query().filter(Monitor::id.eq(target.monitor.id)) {
                certificate_announced: expiry
            })
            .await?;
        }
    }

    Ok(())
}

/// Tells once about every problem that lasts, and again only after it was over and came back.
async fn warn_about_problems(channels: &[NotificationChannel], graph: &Graph) -> laravel::Result<()> {
    let conditions = conditions(graph);
    let told = Announcement::query().get().await?;
    let is_told = |condition: &Condition| told.iter().any(|row| condition.is(&row.subject, &row.stage));
    let over: Vec<u64> = told
        .iter()
        .filter(|row| {
            !conditions
                .iter()
                .any(|condition| condition.is(&row.subject, &row.stage))
        })
        .map(|row| row.id)
        .collect();

    if !over.is_empty() {
        Announcement::query()
            .filter(Announcement::id.is_in(over))
            .delete()
            .await?;
    }

    for kind in [
        ConditionKind::Expiry,
        ConditionKind::Backup,
        ConditionKind::Tunnel,
        ConditionKind::Token,
    ] {
        let new: Vec<&Condition> = conditions
            .iter()
            .filter(|condition| condition.kind == kind && !is_told(condition))
            .collect();

        if !new.is_empty() && deliver(channels, &kind.alert(&new)).await? {
            let rows = new.iter().map(|condition| {
                row!(Announcement {
                    subject: &condition.subject,
                    stage: condition.stage,
                })
            });
            Announcement::insert(rows).await?;
        }
    }

    Ok(())
}

/// Something wrong that lasts, in the same words for a message of its own and in a list.
struct Condition {
    kind: ConditionKind,
    subject: String,
    stage: &'static str,
    name: String,
    detail: String,
}

#[derive(Clone, Copy, PartialEq)]
enum ConditionKind {
    Expiry,
    Backup,
    Tunnel,
    Token,
}

impl Condition {
    fn is(&self, subject: &str, stage: &str) -> bool {
        self.subject == subject && self.stage == stage
    }
}

/// What the problem list shows of the problems that people are told about, and the tokens that a
/// provider refuses, which it doesn't show.
fn conditions(graph: &Graph) -> Vec<Condition> {
    let mut conditions: Vec<Condition> = Vec::new();

    for problem in graph.problems(&graph.paths()) {
        let subject = problem.entity.to_string();
        let reason = problem.values.get("reason").and_then(Value::as_str).unwrap_or_default();
        let (kind, subject, stage, detail) = match problem.code {
            ProblemCode::SubscriptionExpiry
            | ProblemCode::SubscriptionExpiryCritical
            | ProblemCode::SubscriptionExpiryPast => {
                let Some(subscription) = graph.find::<Subscription>(problem.entity.id) else {
                    continue;
                };
                let Some(date) = subscription.expires_on else {
                    continue;
                };
                let stage = match problem.code {
                    ProblemCode::SubscriptionExpiryPast => "past",
                    ProblemCode::SubscriptionExpiryCritical => "critical",
                    _ => "warning",
                };

                // It renews by itself, so it only matters when that didn't happen...
                if subscription.auto_renew == Some(true) && stage != "past" {
                    continue;
                }

                let time = date.strftime("%d/%m/%Y").to_string();
                let detail = if stage == "past" {
                    lang::get!("Its subscription expired on :time.", time = time)
                } else {
                    lang::get!(
                        "Its subscription expires on :time, :days days from now.",
                        time = time,
                        days = graph.days_left(date)
                    )
                };

                // A renewed subscription starts over...
                (ConditionKind::Expiry, format!("{subject}:{date}"), stage, detail)
            }
            ProblemCode::BackupFailed => (
                ConditionKind::Backup,
                subject,
                "backup_failed",
                lang::get!("The latest backup failed: :reason", reason = reason),
            ),
            ProblemCode::RestoreFailed => (
                ConditionKind::Backup,
                subject,
                "restore_failed",
                lang::get!("A backup couldn't be restored: :reason", reason = reason),
            ),
            // Only a part of its connections is lost while it's degraded, and it still works...
            ProblemCode::TunnelDown if problem.severity == Severity::Error => {
                let detail = if problem.values.get("status").and_then(Value::as_str) == Some("inactive") {
                    lang::get!("The tunnel was never connected.")
                } else {
                    lang::get!("The tunnel is disconnected.")
                };

                (ConditionKind::Tunnel, subject, "down", detail)
            }
            _ => continue,
        };

        // Two backup plans of one database are one problem of that database...
        if !conditions.iter().any(|known| known.is(&subject, stage)) {
            conditions.push(Condition {
                kind,
                subject,
                stage,
                name: problem.label,
                detail,
            });
        }
    }

    for account in &graph.accounts {
        if account.failure == Some(SyncFailure::Unauthorized) {
            conditions.push(Condition {
                kind: ConditionKind::Token,
                subject: format!("linked_account:{}", account.id),
                stage: "refused",
                name: account.name.clone(),
                detail: lang::get!(":source refuses its token.", source = account.source.name()),
            });
        }
    }

    conditions
}

impl ConditionKind {
    /// One message about everything of this kind that is new, with a list when that's more than one.
    fn alert(self, conditions: &[&Condition]) -> Alert {
        let count = conditions.len();
        let (link, name) = match self {
            Self::Expiry => (
                "/renewals",
                lang::get!(":count subscriptions expire soon", count = count),
            ),
            Self::Backup => ("/backups", lang::get!(":count backups failed", count = count)),
            Self::Tunnel => ("/hops", lang::get!(":count tunnels are disconnected", count = count)),
            Self::Token => (
                "/syncs",
                lang::get!(":count accounts refuse their tokens", count = count),
            ),
        };
        let (name, reason, items) = match conditions {
            [condition] => (condition.name.clone(), condition.detail.clone(), Vec::new()),
            _ => (
                name,
                String::new(),
                conditions
                    .iter()
                    .map(|condition| format!("{}: {}", condition.name, condition.detail))
                    .collect(),
            ),
        };

        Alert {
            kind: AlertKind::Problem,
            name,
            reason,
            items,
            place: None,
            since: None,
            until: None,
            link,
        }
    }
}

/// Sends an alert to every channel, and returns whether any of them got it.
async fn deliver(channels: &[NotificationChannel], alert: &Alert) -> laravel::Result<bool> {
    let mut is_delivered = false;

    for channel in channels {
        let failure = send(channel, alert).await?.err();
        is_delivered |= failure.is_none();

        let mut channel = channel.clone();
        let sent_at = match failure {
            None => Some(laravel::now().timestamp()),
            Some(_) => channel.sent_at,
        };
        update!(channel {
            sent_at,
            failure: failure.map(|failure| failure.explain()),
        })
        .await?;
    }

    Ok(is_delivered)
}

async fn send(channel: &NotificationChannel, alert: &Alert) -> laravel::Result<Result<(), TelegramError>> {
    let chat = channel.chat()?;
    let text = |is_html| alert.text(channel.message(alert.kind), &channel.timezone, is_html);

    Ok(match chat.send(&text(true)?, true).await {
        // A message that looks odd is better than none...
        Err(TelegramError::Markup(_)) => chat.send(&text(false)?, false).await,
        result => result,
    })
}
