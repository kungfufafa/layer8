use std::collections::BTreeMap;

use laravel::lang;
use laravel::model::update;
use laravel::prelude::*;
use laravel::time::Timestamp;

use crate::graph::{Graph, Target};
use crate::models::{Alert, AlertKind, Monitor, MonitorStatus, NotificationChannel, Outage, format_time};
use crate::support::telegram::TelegramError;

/// After this long, nobody needs to hear anymore that something came back.
const RECENT_HOURS: i64 = 24;

/// Tells every channel what went down, came back, or is about to expire. What couldn't be sent to any
/// of them is tried again the next time.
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

    warn_about_certificates(&channels, &targets).await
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
