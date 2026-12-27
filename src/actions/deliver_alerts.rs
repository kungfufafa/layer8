//! Brings every alert to every channel on its own. A channel that fails is tried again later without the others
//! hearing twice, a slow one holds up nobody else, and an alert that was decided on isn't lost when a process
//! dies: each sending is a row, and whoever sends it first claims it.

use std::collections::BTreeMap;

use laravel::model::{row, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{crypt, db, lang, task};

use crate::actions::{send_email, send_one};
use crate::graph::Graph;
use crate::jobs::DeliverAlerts;
use crate::support::tokens::random_token;
use crate::models::{
    Alert, AlertSending, Destination, EntityType, Heartbeat, NotificationChannel, Process, SendingState,
};

/// How often a sending is tried before it counts as failed.
pub const ATTEMPTS: i32 = 4;

/// How long to wait before each try after the first.
const BACKOFF_MINUTES: [i64; 3] = [1, 5, 15];

/// How long the queue has to take a job before the scheduler sends it itself, because a worker that runs a
/// backup takes nothing else for hours.
const PATIENCE_MINUTES: i64 = 2;

/// How long whoever claimed a sending has, which is longer than a job may run, so that only a dead process
/// loses its claim.
const LEASE_MINUTES: i64 = 10;

/// How many sendings one claim takes, each of which may take Telegram 40 seconds.
const BATCH: u64 = 5;

/// How long one process keeps claiming more for the same channel.
const BUDGET_SECONDS: i64 = 120;

/// How long a sending is remembered after it arrived or failed.
const KEPT_HOURS: i64 = 30 * 24;

/// Queues an alert for every channel in the same transaction as `told`, which remembers what it's about as told,
/// so that it's queued once or not at all.
pub async fn announce(
    channels: &[NotificationChannel],
    graph: &Graph,
    alert: Alert,
    told: impl AsyncFnOnce() -> laravel::Result<()>,
) -> laravel::Result<()> {
    let payload = crypt::encrypt_string(&serde_json::to_string(&with_clients(alert, graph))?)?;
    let now = laravel::now().timestamp();
    let rows = channels.iter().map(|channel| {
        row!(AlertSending {
            notification_channel_id: channel.id,
            payload: &payload,
            state: SendingState::Queued,
            next_try_at: now,
            created_at: now,
        })
    });

    db::transaction(async move |_| {
        AlertSending::insert(rows).await?;
        told().await
    })
    .await
}

/// Starts what is due: new sendings, tries again, and what a dead process left. The queue sends them, unless it
/// didn't take them in time or its worker is known to have stopped, when this sends them itself.
pub async fn send_due(heartbeats: &[Heartbeat]) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    give_up_on_the_dead(now).await?;
    forget_old(now).await?;

    let mut channels: BTreeMap<u64, Vec<Option<Timestamp>>> = BTreeMap::new();
    for sending in AlertSending::query().filter(is_due(now)).get().await? {
        channels
            .entry(sending.notification_channel_id)
            .or_default()
            .push(sending.dispatched_at);
    }

    let is_worker_stopped = Process::stopped(heartbeats).contains(&Process::Worker);
    let overdue = now - PATIENCE_MINUTES.minutes();
    let mut here = Vec::new();

    for (channel_id, dispatched) in channels {
        let Some(channel) = NotificationChannel::find(channel_id).await? else {
            continue;
        };

        if is_worker_stopped || dispatched.iter().all(|at| at.is_some_and(|at| at < overdue)) {
            here.push(channel);
        } else if dispatched.iter().any(Option::is_none) {
            dispatch(channel, now).await?;
        }
    }

    task::map(here, 4, async |channel| deliver_due(&channel).await).await?;

    Ok(())
}

/// Sends what is due for one channel, a few at a time, until nothing is left or its time is up. Email takes all
/// of them at once, so that several problems make one message.
pub async fn deliver_due(channel: &NotificationChannel) -> laravel::Result<()> {
    let started = laravel::now().timestamp();

    loop {
        let claim = claim(channel.id).await?;
        if claim.sendings.is_empty() {
            return Ok(());
        }

        if channel.is_paused {
            let ids: Vec<u64> = claim.sendings.iter().map(|sending| sending.id).collect();
            AlertSending::query()
                .filter(AlertSending::id.is_in(ids))
                .delete()
                .await?;

            return Ok(());
        }

        claim.deliver(channel).await?;

        if laravel::now().timestamp() > started + BUDGET_SECONDS.seconds() {
            return Ok(());
        }
    }
}

/// What one process took over to send.
struct Claim {
    token: String,
    sendings: Vec<AlertSending>,
}

/// Takes what is due for a channel, which no other process can take until the lease is up.
async fn claim(channel_id: u64) -> laravel::Result<Claim> {
    let now = laravel::now().timestamp();
    let ids = AlertSending::query()
        .filter(AlertSending::notification_channel_id.eq(channel_id) & is_due(now))
        .order_by(AlertSending::id)
        .limit(BATCH)
        .pluck(AlertSending::id)
        .await?;
    let token = random_token()?;

    if !ids.is_empty() {
        // The condition is read again in the update, so of two processes only one takes each row...
        update!(AlertSending::query().filter(AlertSending::id.is_in(ids) & is_due(now)) {
            state: SendingState::Sending,
            claim: &token,
            claimed_at: now,
            attempts += 1,
        })
        .await?;
    }

    let sendings = AlertSending::query()
        .filter(AlertSending::claim.eq(&token))
        .order_by(AlertSending::id)
        .get()
        .await?;

    Ok(Claim { token, sendings })
}

impl Claim {
    async fn deliver(&self, channel: &NotificationChannel) -> laravel::Result<()> {
        let destination = match channel.destination() {
            Ok(destination) => destination,
            Err(_) => {
                let reason = lang::get!("Its settings can't be read with this APP_KEY. Enter them again.");
                return self.record_all(channel, &Err(reason), true).await;
            }
        };
        let mut alerts = Vec::new();
        for sending in &self.sendings {
            match sending.alert() {
                Ok(alert) => alerts.push((sending, alert)),
                Err(_) => {
                    let reason = lang::get!("This alert can't be read with this APP_KEY.");
                    self.record(channel, sending, &Err(reason), true).await?;
                }
            }
        }

        if let Destination::Email(mailbox) = &destination {
            let all: Vec<Alert> = alerts.iter().map(|(_, alert)| alert.clone()).collect();
            let outcome = send_email(mailbox, &channel.timezone, &all).await;
            for (sending, _) in &alerts {
                self.record(channel, sending, &outcome, false).await?;
            }

            return Ok(());
        }

        for (sending, alert) in &alerts {
            let outcome = send_one(channel, &destination, &sending.id.to_string(), alert).await;
            self.record(channel, sending, &outcome, false).await?;
        }

        Ok(())
    }

    async fn record_all(
        &self,
        channel: &NotificationChannel,
        outcome: &Result<(), String>,
        is_final: bool,
    ) -> laravel::Result<()> {
        for sending in &self.sendings {
            self.record(channel, sending, outcome, is_final).await?;
        }

        Ok(())
    }

    /// Remembers how a try went, only while the sending is still this claim's, and the channel shows it.
    async fn record(
        &self,
        channel: &NotificationChannel,
        sending: &AlertSending,
        outcome: &Result<(), String>,
        is_final: bool,
    ) -> laravel::Result<()> {
        let now = laravel::now().timestamp();
        let theirs =
            AlertSending::query().filter(AlertSending::id.eq(sending.id) & AlertSending::claim.eq(&self.token));

        match outcome {
            Ok(()) => {
                update!(theirs {
                    state: SendingState::Sent,
                    claim: None,
                    sent_at: now,
                    failure: None,
                })
                .await?;
                record_success(channel.id).await
            }
            Err(reason) => {
                let is_last = is_final || sending.attempts >= ATTEMPTS;
                let wait = BACKOFF_MINUTES[usize::try_from(sending.attempts - 1)
                    .unwrap_or(0)
                    .min(BACKOFF_MINUTES.len() - 1)];
                update!(theirs {
                    state: if is_last {
                        SendingState::Failed
                    } else {
                        SendingState::Queued
                    },
                    claim: None,
                    next_try_at: now + wait.minutes(),
                    dispatched_at: None,
                    failure: reason,
                })
                .await?;
                record_failure(channel.id, reason).await
            }
        }
    }
}

/// A channel that took something works again.
pub async fn record_success(channel_id: u64) -> laravel::Result<()> {
    update!(NotificationChannel::query().filter(NotificationChannel::id.eq(channel_id)) {
        sent_at: laravel::now().timestamp(),
        failure: None,
        failed_at: None,
    })
    .await?;

    Ok(())
}

async fn record_failure(channel_id: u64, reason: &str) -> laravel::Result<()> {
    update!(NotificationChannel::query().filter(NotificationChannel::id.eq(channel_id)) {
        failure: reason,
        failed_at: laravel::now().timestamp(),
    })
    .await?;

    Ok(())
}

/// Queued and waiting for its turn, or claimed by a process that died, while it has tries left.
fn is_due(now: Timestamp) -> db::Condition {
    let lease = now - LEASE_MINUTES.minutes();

    (AlertSending::state.eq(SendingState::Queued) & AlertSending::next_try_at.le(now))
        | (AlertSending::state.eq(SendingState::Sending)
            & AlertSending::claimed_at.lt(lease)
            & AlertSending::attempts.lt(ATTEMPTS))
}

/// A process that died on the last try may have sent it, so it's told as failed rather than sent again.
async fn give_up_on_the_dead(now: Timestamp) -> laravel::Result<()> {
    let dead = AlertSending::state.eq(SendingState::Sending)
        & AlertSending::claimed_at.lt(now - LEASE_MINUTES.minutes())
        & AlertSending::attempts.ge(ATTEMPTS);

    update!(AlertSending::query().filter(dead) {
        state: SendingState::Failed,
        claim: None,
        failure: lang::get!("Layer8 stopped while it was sending this, so it may not have arrived."),
    })
    .await?;

    Ok(())
}

async fn forget_old(now: Timestamp) -> laravel::Result<()> {
    AlertSending::query()
        .filter(AlertSending::state.is_in([SendingState::Sent, SendingState::Failed]))
        .filter(AlertSending::created_at.lt(now - KEPT_HOURS.hours()))
        .delete()
        .await?;

    Ok(())
}

/// Hands a channel's due sendings to the queue, noting when, so that the scheduler takes over if it waits.
async fn dispatch(channel: NotificationChannel, now: Timestamp) -> laravel::Result<()> {
    update!(AlertSending::query().filter(
        AlertSending::notification_channel_id.eq(channel.id) & is_due(now) & AlertSending::dispatched_at.is_null()
    ) {
        dispatched_at: now,
    })
    .await?;

    DeliverAlerts { channel }.dispatch().await?;

    Ok(())
}

/// Names the clients of what an alert is about, from the whole inventory, because channels hear everything.
fn with_clients(mut alert: Alert, graph: &Graph) -> Alert {
    for item in &mut alert.items {
        let mut parts = item.subject.split(':');
        let (Some(name), Some(id)) = (parts.next(), parts.next().and_then(|id| id.parse().ok())) else {
            continue;
        };
        let Some(entity_type) = EntityType::all().find(|entity_type| entity_type.name() == name) else {
            continue;
        };

        item.clients = graph
            .clients_of(entity_type.key(id))
            .into_iter()
            .filter_map(|id| graph.find::<crate::models::Client>(id))
            .map(|client| client.name.clone())
            .collect();
    }

    alert
}
