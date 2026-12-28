//! Brings every alert to every channel on its own. A channel that fails is tried again later without the others
//! hearing twice, a slow one holds up nobody else, and an alert that was decided on isn't lost when a process
//! dies: each sending is a row, and whoever sends it first claims it. A sending lives as long as what it says is
//! true, so that nobody is left without it while it's true and nobody hears it once it isn't.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;

use laravel::model::{row, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::{crypt, db, lang, task};

use crate::actions::{send_email, send_one};
use crate::graph::{Graph, Windows};
use crate::jobs::DeliverAlerts;
use crate::models::{
    Alert, AlertSending, Announcement, ChannelKind, Client, Destination, EntityKey, EntityType, Heartbeat, Monitor,
    NotificationChannel, Outage, Process, SendingState,
};
use crate::support::tokens::random_token;

/// How often a sending about something that happened once is tried before it counts as failed.
pub const ATTEMPTS: i32 = 4;

/// How long to wait before each try after the first.
const BACKOFF_MINUTES: [i64; 3] = [1, 5, 15];

/// How long a sending about something that lasts waits after its first four tries, each time again.
const LASTING_MINUTES: i64 = 60;

/// How long the queue has to take a job before the scheduler sends it itself, because a worker that runs a
/// backup takes nothing else for hours.
const PATIENCE_MINUTES: i64 = 2;

/// How long whoever claimed a sending has, which is longer than a job may run, so that only a dead process
/// loses its claim.
const LEASE_MINUTES: i64 = 10;

/// How many sendings one claim takes, each of which may take Telegram 40 seconds. Email takes all of them.
const BATCH: usize = 5;

/// How long one process keeps claiming more for the same channel.
const BUDGET_SECONDS: i64 = 120;

/// How long a sending is remembered after it arrived, failed, or was dropped.
const KEPT_HOURS: i64 = 30 * 24;

const WAITING: [SendingState; 2] = [SendingState::Queued, SendingState::Sending];

/// What a sending says is true, which decides how long it's tried and when it's dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subject {
    /// An outage that hasn't ended.
    Down(u64),
    /// An outage that ended, while its monitor didn't go down again.
    Up(u64),
    /// The certificate of a monitor, which expires at this second.
    Certificate { monitor_id: u64, expires_at: i64 },
    /// A problem that is remembered as told.
    Problem { subject: String, stage: String },
    /// The monitor that a down or up is about, which is true of nothing by itself, so that what a channel last
    /// heard about a monitor can be found.
    Monitor(u64),
    /// An item that the alert names, such as `data_store:5`, which is true of nothing by itself, so that a window
    /// knows what it covers.
    Item(String),
}

impl fmt::Display for Subject {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Down(id) => write!(formatter, "down:{id}"),
            Self::Up(id) => write!(formatter, "up:{id}"),
            Self::Certificate { monitor_id, expires_at } => {
                write!(formatter, "certificate:{monitor_id}:{expires_at}")
            }
            Self::Problem { subject, stage } => write!(formatter, "problem:{stage}:{subject}"),
            Self::Monitor(id) => write!(formatter, "monitor:{id}"),
            Self::Item(key) => write!(formatter, "item:{key}"),
        }
    }
}

impl Subject {
    fn parse(text: &str) -> Option<Self> {
        let (kind, rest) = text.split_once(':')?;

        match kind {
            "down" => Some(Self::Down(rest.parse().ok()?)),
            "up" => Some(Self::Up(rest.parse().ok()?)),
            "monitor" => Some(Self::Monitor(rest.parse().ok()?)),
            "item" => Some(Self::Item(rest.to_owned())),
            "certificate" => {
                let (monitor_id, expires_at) = rest.split_once(':')?;

                Some(Self::Certificate {
                    monitor_id: monitor_id.parse().ok()?,
                    expires_at: expires_at.parse().ok()?,
                })
            }
            "problem" => {
                let (stage, subject) = rest.split_once(':')?;

                Some(Self::Problem {
                    subject: subject.to_owned(),
                    stage: stage.to_owned(),
                })
            }
            _ => None,
        }
    }
}

/// Queues an alert for every channel in the same transaction as `told`, which remembers what it's about as told,
/// so that it's queued once or not at all.
pub async fn announce(
    channels: &[NotificationChannel],
    graph: &Graph,
    alert: Alert,
    about: &[Subject],
    told: impl AsyncFnOnce() -> laravel::Result<()>,
) -> laravel::Result<()> {
    let items = alert.items.iter().map(|item| Subject::Item(item.subject.clone()));
    let subjects: Vec<String> = about
        .iter()
        .cloned()
        .chain(items)
        .map(|subject| subject.to_string())
        .collect();
    let payload = crypt::encrypt_string(&serde_json::to_string(&with_clients(alert, graph))?)?;
    let now = laravel::now().timestamp();
    let rows = channels.iter().map(|channel| {
        row!(AlertSending {
            notification_channel_id: channel.id,
            payload: &payload,
            subjects: &subjects,
            lasts: !about.is_empty(),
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

pub async fn ups_by_channel(
    channels: &[NotificationChannel],
    recovered: &[Outage],
) -> laravel::Result<Vec<(NotificationChannel, BTreeSet<u64>)>> {
    let ups: Vec<Subject> = recovered.iter().map(|outage| Subject::Up(outage.id)).collect();
    let facts = Facts::about(&ups).await?;

    Ok(channels
        .iter()
        .map(|channel| {
            let ids = recovered
                .iter()
                .filter(|outage| facts.is_up_news(channel.id, outage.id) && !facts.already_up(channel.id, outage.id))
                .map(|outage| outage.id)
                .collect();
            (channel.clone(), ids)
        })
        .filter(|(_, ids): &(NotificationChannel, BTreeSet<u64>)| !ids.is_empty())
        .collect())
}

/// Hands what is due to the queue: new sendings, tries again, and what a dead process left. It never waits for a
/// channel, so that the checks of the next minute don't wait either.
pub async fn hand_out_due() -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    drop_what_is_over().await?;
    give_up_on_the_dead(now).await?;
    if let Err(error) = forget_old(now).await {
        tracing::warn!(%error, "could not remove old alert sendings");
    }

    for (channel, dispatched) in due_by_channel(now).await? {
        if dispatched.iter().any(Option::is_none) {
            dispatch(channel, now).await?;
        }
    }

    Ok(())
}

/// Sends what the queue didn't take in time, or everything due when its worker is known to have stopped.
pub async fn send_overdue() -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let heartbeats = Heartbeat::query().get().await?;
    let is_worker_stopped = Process::stopped(&heartbeats).contains(&Process::Worker);
    let overdue = now - PATIENCE_MINUTES.minutes();

    // The oldest that the queue was given decides, so that new alerts don't keep the scheduler waiting...
    let here: Vec<NotificationChannel> = due_by_channel(now)
        .await?
        .into_iter()
        .filter(|(_, dispatched)| is_worker_stopped || dispatched.iter().flatten().any(|at| *at < overdue))
        .map(|(channel, _)| channel)
        .collect();

    task::map(here, 4, async |channel| deliver_due(&channel).await).await?;

    Ok(())
}

/// The channels that something is due for, which aren't paused, with when the queue was given each of it. What
/// a window holds back isn't due.
async fn due_by_channel(now: Timestamp) -> laravel::Result<Vec<(NotificationChannel, Vec<Option<Timestamp>>)>> {
    let due = AlertSending::query().filter(is_due(now)).get().await?;
    let held = held_until(&due, now).await?;
    let mut dispatched: BTreeMap<u64, Vec<Option<Timestamp>>> = BTreeMap::new();
    for sending in due.iter().filter(|sending| !held.contains_key(&sending.id)) {
        dispatched
            .entry(sending.notification_channel_id)
            .or_default()
            .push(sending.dispatched_at);
    }

    let channels = NotificationChannel::query()
        .filter(NotificationChannel::id.is_in(dispatched.keys().copied().collect::<Vec<_>>()))
        .filter(NotificationChannel::is_paused.eq(false))
        .get()
        .await?;

    Ok(channels
        .into_iter()
        .filter_map(|channel| Some((dispatched.remove(&channel.id)?, channel)))
        .map(|(dispatched, channel)| (channel, dispatched))
        .collect())
}

/// Sends what is due for one channel, oldest first, until nothing is left or its time is up. Email takes all of
/// it at once, so that several problems make one message.
pub async fn deliver_due(channel: &NotificationChannel) -> laravel::Result<()> {
    let started = laravel::now().timestamp();

    // The job carries the channel as it was when it was handed out...
    while let Some(channel) = NotificationChannel::find(channel.id).await? {
        let claim = claim(&channel).await?;
        if claim.sendings.is_empty() {
            return Ok(());
        }

        claim.deliver(&channel).await?;

        if laravel::now().timestamp() > started + BUDGET_SECONDS.seconds() {
            return Ok(());
        }
    }

    Ok(())
}

/// Hands a channel to the queue at once, for what waits for it to go out without waiting for the next minute.
pub async fn send_soon(channel: NotificationChannel) -> laravel::Result<()> {
    try_again_now(channel.id).await?;

    dispatch(channel, laravel::now().timestamp()).await
}

/// What waits for a channel that works again, or whose settings changed, is tried at once, not after what its
/// failures made it wait.
pub async fn try_again_now(channel_id: u64) -> laravel::Result<()> {
    update!(AlertSending::query().filter(
        AlertSending::notification_channel_id.eq(channel_id) & AlertSending::state.eq(SendingState::Queued)
    ) {
        next_try_at: laravel::now().timestamp(),
        dispatched_at: None,
    })
    .await?;

    Ok(())
}

/// Drops what waits although nothing that it says is true anymore. Whoever ends an outage or forgets a problem
/// calls this in the same transaction, and every claim calls it too. What a live process is sending now is left
/// to it, so that whether it arrived is remembered.
pub async fn drop_what_is_over() -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    let waiting = AlertSending::query()
        .filter(AlertSending::lasts.eq(true) & is_left(now))
        .get()
        .await?;

    if waiting.is_empty() {
        return Ok(());
    }

    let subjects: Vec<Subject> = waiting
        .iter()
        .flat_map(|sending| sending.subjects.iter().filter_map(|text| Subject::parse(text)))
        .collect();
    let facts = Facts::about(&subjects).await?;
    let over: Vec<u64> = waiting
        .iter()
        .filter(|sending| !facts.hold(sending))
        .map(|sending| sending.id)
        .collect();

    if !over.is_empty() {
        update!(AlertSending::query().filter(AlertSending::id.is_in(over) & is_left(now)) {
            state: SendingState::Dropped,
            claim: None,
        })
        .await?;
    }

    Ok(())
}

/// Queued, or claimed by a process that died.
fn is_left(now: Timestamp) -> db::Condition {
    AlertSending::state.eq(SendingState::Queued)
        | (AlertSending::state.eq(SendingState::Sending) & AlertSending::claimed_at.lt(now - LEASE_MINUTES.minutes()))
}

/// What some subjects are about, read at once.
struct Facts {
    told: BTreeSet<(String, String)>,
    outages: HashMap<u64, Outage>,
    /// The latest outage of each monitor, after which an older one's end is no longer the news.
    latest: HashMap<u64, u64>,
    certificates: HashMap<u64, Option<i64>>,
    /// Every sending about the monitors whose outages ended, for what each channel last heard about them.
    heard: Vec<AlertSending>,
    told_before_tracking: BTreeSet<u64>,
}

impl Facts {
    async fn about(subjects: &[Subject]) -> laravel::Result<Self> {
        let outage_ids: Vec<u64> = subjects
            .iter()
            .filter_map(|subject| match subject {
                Subject::Down(id) | Subject::Up(id) => Some(*id),
                _ => None,
            })
            .collect();
        let monitor_ids: Vec<u64> = subjects
            .iter()
            .filter_map(|subject| match subject {
                Subject::Certificate { monitor_id, .. } => Some(*monitor_id),
                _ => None,
            })
            .collect();

        let outages: HashMap<u64, Outage> = match outage_ids.is_empty() {
            true => HashMap::new(),
            false => Outage::query()
                .filter(Outage::id.is_in(outage_ids))
                .get()
                .await?
                .into_iter()
                .map(|outage| (outage.id, outage))
                .collect(),
        };
        let watched: BTreeSet<u64> = outages.values().map(|outage| outage.monitor_id).collect();
        let mut latest = HashMap::new();
        let mut told_before_tracking = BTreeSet::new();
        if !watched.is_empty() {
            for outage in Outage::query()
                .filter(Outage::monitor_id.is_in(watched.clone()))
                .get()
                .await?
            {
                let newest = latest.entry(outage.monitor_id).or_insert(outage.id);
                *newest = (*newest).max(outage.id);
                if outage.is_announced && !outage.tracks_delivery {
                    told_before_tracking.insert(outage.monitor_id);
                }
            }
        }
        let certificates = match monitor_ids.is_empty() {
            true => HashMap::new(),
            false => Monitor::query()
                .filter(Monitor::id.is_in(monitor_ids))
                .get()
                .await?
                .into_iter()
                .map(|monitor| (monitor.id, monitor.certificate_expires_at.map(Timestamp::as_second)))
                .collect(),
        };
        let ended: BTreeSet<u64> = subjects
            .iter()
            .filter_map(|subject| match subject {
                Subject::Up(id) => outages.get(id).map(|outage| outage.monitor_id),
                _ => None,
            })
            .collect();
        let heard = sendings_about(&ended).await?;
        let told = match subjects
            .iter()
            .any(|subject| matches!(subject, Subject::Problem { .. }))
        {
            true => Announcement::query()
                .get()
                .await?
                .into_iter()
                .map(|row| (row.subject, row.stage))
                .collect(),
            false => BTreeSet::new(),
        };

        Ok(Self {
            told,
            outages,
            latest,
            certificates,
            heard,
            told_before_tracking,
        })
    }

    /// Whether anything that a sending says is still true.
    fn hold(&self, sending: &AlertSending) -> bool {
        sending
            .subjects
            .iter()
            .filter_map(|text| Subject::parse(text))
            .any(|subject| match subject {
                Subject::Down(id) => self.outages.get(&id).is_some_and(|outage| outage.ended_at.is_none()),
                Subject::Up(id) => self.is_up_news(sending.notification_channel_id, id),
                Subject::Certificate { monitor_id, expires_at } => {
                    self.certificates.get(&monitor_id) == Some(&Some(expires_at))
                }
                Subject::Problem { subject, stage } => self.told.contains(&(subject, stage)),
                Subject::Monitor(_) | Subject::Item(_) => false,
            })
    }

    fn is_up_news(&self, channel_id: u64, outage_id: u64) -> bool {
        let Some(outage) = self.outages.get(&outage_id) else {
            return false;
        };
        if outage.ended_at.is_none() || self.latest.get(&outage.monitor_id) != Some(&outage_id) {
            return false;
        }

        last_word_is_down(channel_id, outage.monitor_id, &self.heard, &self.told_before_tracking)
    }

    fn already_up(&self, channel_id: u64, outage_id: u64) -> bool {
        let up = Subject::Up(outage_id).to_string();
        self.heard.iter().any(|sending| {
            sending.notification_channel_id == channel_id
                && sending.subjects.contains(&up)
                && (sending.state == SendingState::Sent || WAITING.contains(&sending.state))
        })
    }
}

/// A channel's last word about a monitor is down when the last sending it heard or will hear says down, or when
/// nothing was recorded because it was told before sendings were remembered.
fn last_word_is_down(
    channel_id: u64,
    monitor_id: u64,
    heard: &[AlertSending],
    told_before_tracking: &BTreeSet<u64>,
) -> bool {
    let monitor = Subject::Monitor(monitor_id).to_string();
    match heard
        .iter()
        .filter(|sending| sending.notification_channel_id == channel_id && sending.subjects.contains(&monitor))
        .filter(|sending| {
            sending.state == SendingState::Sent || (tells_down(sending) && WAITING.contains(&sending.state))
        })
        .max_by_key(|sending| sending.id)
    {
        Some(sending) => tells_down(sending),
        None => told_before_tracking.contains(&monitor_id),
    }
}

/// Whether a sending tells that something went down, rather than that it came up.
fn tells_down(sending: &AlertSending) -> bool {
    sending
        .subjects
        .iter()
        .any(|text| matches!(Subject::parse(text), Some(Subject::Down(_))))
}

async fn sendings_about(monitors: &BTreeSet<u64>) -> laravel::Result<Vec<AlertSending>> {
    let mut sendings = BTreeMap::new();
    let ids: Vec<_> = monitors.iter().copied().collect();
    for batch in ids.chunks(200) {
        let condition = batch
            .iter()
            .map(|id| AlertSending::subjects.json_contains(Subject::Monitor(*id).to_string()))
            .reduce(|all, one| all | one)
            .expect("a chunk is never empty");
        for sending in AlertSending::query().filter(condition).get().await? {
            sendings.insert(sending.id, sending);
        }
    }

    Ok(sendings.into_values().collect())
}

/// Until when a window holds back each of these sendings: as long as everything that it is about is muted.
pub async fn held_until(sendings: &[AlertSending], now: Timestamp) -> laravel::Result<BTreeMap<u64, Timestamp>> {
    if sendings.is_empty() {
        return Ok(BTreeMap::new());
    }
    let windows = Windows::ending_after(now).await?;
    if !windows.iter().any(|window| window.is_open_at(now)) {
        return Ok(BTreeMap::new());
    }

    let graph = Graph::load().await?;
    let until = |sending: &AlertSending| match items_of(&graph, sending)[..] {
        [] => graph.muted_until(&windows, None, now),
        ref items => items
            .iter()
            .map(|item| graph.muted_until(&windows, *item, now))
            .collect::<Option<Vec<Timestamp>>>()?
            .into_iter()
            .min(),
    };

    Ok(sendings
        .iter()
        .filter_map(|sending| Some((sending.id, until(sending)?)))
        .collect())
}

/// The items that a sending is about. One from before they were remembered names them by what it says, and one
/// that says nothing about the inventory, such as that Layer8 stopped, is about everything.
fn items_of(graph: &Graph, sending: &AlertSending) -> Vec<Option<EntityKey>> {
    let subjects: Vec<Subject> = sending
        .subjects
        .iter()
        .filter_map(|text| Subject::parse(text))
        .collect();
    let remembered: Vec<Option<EntityKey>> = subjects
        .iter()
        .filter_map(|subject| match subject {
            Subject::Item(key) => Some(graph.item_of(key)),
            _ => None,
        })
        .collect();
    if !remembered.is_empty() {
        return remembered;
    }

    subjects
        .iter()
        .filter_map(|subject| match subject {
            Subject::Monitor(id) | Subject::Certificate { monitor_id: id, .. } => {
                Some(graph.item_of(&format!("monitor:{id}")))
            }
            Subject::Problem { subject, .. } => Some(graph.item_of(subject)),
            _ => None,
        })
        .collect()
}

/// What one process took over to send.
struct Claim {
    token: String,
    sendings: Vec<AlertSending>,
}

/// Takes what waits for a channel, oldest first, as soon as any of it is due, so that a channel hears everything
/// in its order. No other process can take it until the lease is up. A channel that fails is tried with one
/// sending, and the rest follow once that arrived. An "up" waits while the "down" that it follows still waits for
/// the same channel, so that a channel never hears them the wrong way round. Nothing is taken for a paused
/// channel, which hears what is still true once it's resumed.
async fn claim(channel: &NotificationChannel) -> laravel::Result<Claim> {
    drop_what_is_over().await?;

    let now = laravel::now().timestamp();
    let token = random_token()?;
    let mine = AlertSending::notification_channel_id.eq(channel.id);
    let ready = match channel.is_paused {
        true => Vec::new(),
        false => {
            AlertSending::query()
                .filter(mine.clone() & is_ready(now))
                .order_by(AlertSending::id)
                .get()
                .await?
        }
    };
    let held = held_until(&ready, now).await?;
    let ready: Vec<&AlertSending> = ready.iter().filter(|sending| !held.contains_key(&sending.id)).collect();
    let is_due = |sending: &&AlertSending| sending.state != SendingState::Queued || sending.next_try_at <= now;
    // A channel that fails is tried when its oldest sending's turn comes, so that what is new for it doesn't
    // make it be tried each minute.
    let is_its_turn = match channel.failing_since {
        Some(_) => ready.first().is_some_and(is_due),
        None => ready.iter().any(is_due),
    };
    if !is_its_turn {
        return Ok(Claim {
            token,
            sendings: Vec::new(),
        });
    }

    let waiting = AlertSending::query()
        .filter(mine & AlertSending::state.is_in(WAITING))
        .get()
        .await?;
    let unheard: BTreeSet<&String> = waiting.iter().flat_map(|sending| sending.subjects.iter()).collect();
    let ids: Vec<u64> = ready
        .iter()
        .filter(|sending| {
            !sending.subjects.iter().any(|text| match Subject::parse(text) {
                Some(Subject::Up(id)) => unheard.contains(&Subject::Down(id).to_string()),
                _ => false,
            })
        })
        .map(|sending| sending.id)
        .take(match channel.kind {
            ChannelKind::Email => usize::MAX,
            _ if channel.failing_since.is_some() => 1,
            _ => BATCH,
        })
        .collect();

    if !ids.is_empty() {
        // The condition is read again in the update, so of two processes only one takes each row...
        update!(AlertSending::query().filter(AlertSending::id.is_in(ids) & is_ready(now)) {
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
                for sending in &self.sendings {
                    self.record(channel, sending, &Err(reason.clone()), false).await?;
                }

                return Ok(());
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

            // What comes after waits behind it, rather than each taking the channel's time limit...
            if outcome.is_err() {
                return self.release().await;
            }
        }

        Ok(())
    }

    /// Gives back what this claim didn't try, as it was before.
    async fn release(&self) -> laravel::Result<()> {
        update!(AlertSending::query().filter(
            AlertSending::claim.eq(&self.token) & AlertSending::state.eq(SendingState::Sending)
        ) {
            state: SendingState::Queued,
            claim: None,
            attempts -= 1,
        })
        .await?;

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
                let is_last = is_final || (!sending.lasts && sending.attempts >= ATTEMPTS);
                update!(theirs {
                    state: if is_last {
                        SendingState::Failed
                    } else {
                        SendingState::Queued
                    },
                    claim: None,
                    next_try_at: now + wait_after(sending.attempts).minutes(),
                    dispatched_at: None,
                    failure: reason,
                })
                .await?;
                record_failure(channel.id, reason).await
            }
        }
    }
}

/// How long to wait after a try that failed: a little longer each time, and then every hour.
fn wait_after(attempts: i32) -> i64 {
    usize::try_from(attempts - 1)
        .ok()
        .and_then(|index| BACKOFF_MINUTES.get(index))
        .copied()
        .unwrap_or(LASTING_MINUTES)
}

/// A channel that took something works again, so what waits for it is due at once.
pub async fn record_success(channel_id: u64) -> laravel::Result<()> {
    update!(NotificationChannel::query().filter(NotificationChannel::id.eq(channel_id)) {
        sent_at: laravel::now().timestamp(),
        failure: None,
        failed_at: None,
        failing_since: None,
    })
    .await?;

    try_again_now(channel_id).await
}

async fn record_failure(channel_id: u64, reason: &str) -> laravel::Result<()> {
    let now = laravel::now().timestamp();
    update!(NotificationChannel::query().filter(NotificationChannel::id.eq(channel_id)) {
        failure: reason,
        failed_at: now,
    })
    .await?;
    update!(NotificationChannel::query().filter(
        NotificationChannel::id.eq(channel_id) & NotificationChannel::failing_since.is_null()
    ) {
        failing_since: now,
    })
    .await?;

    Ok(())
}

/// Queued and waiting for its turn, or claimed by a process that died, while it may be tried again.
fn is_due(now: Timestamp) -> db::Condition {
    (AlertSending::state.eq(SendingState::Queued) & AlertSending::next_try_at.le(now)) | is_dead_and_triable(now)
}

/// Queued, whether its turn came or not, or claimed by a process that died, while it may be tried again.
fn is_ready(now: Timestamp) -> db::Condition {
    AlertSending::state.eq(SendingState::Queued) | is_dead_and_triable(now)
}

fn is_dead_and_triable(now: Timestamp) -> db::Condition {
    AlertSending::state.eq(SendingState::Sending)
        & AlertSending::claimed_at.lt(now - LEASE_MINUTES.minutes())
        & (AlertSending::attempts.lt(ATTEMPTS) | AlertSending::lasts.eq(true))
}

/// A process that died on the last try of something that happened once may have sent it, so it's told as failed
/// rather than sent again.
async fn give_up_on_the_dead(now: Timestamp) -> laravel::Result<()> {
    let dead = AlertSending::state.eq(SendingState::Sending)
        & AlertSending::claimed_at.lt(now - LEASE_MINUTES.minutes())
        & AlertSending::attempts.ge(ATTEMPTS)
        & AlertSending::lasts.eq(false);

    update!(AlertSending::query().filter(dead) {
        state: SendingState::Failed,
        claim: None,
        failure: lang::get!("Layer8 stopped while it was sending this, so it may not have arrived."),
    })
    .await?;

    Ok(())
}

/// Forgets what was sent a while ago, apart from what a channel heard last about a monitor while that is that it's
/// down, so that the channel hears that it's up again however long that takes.
async fn forget_old(now: Timestamp) -> laravel::Result<()> {
    let old = AlertSending::query()
        .filter(AlertSending::state.is_in([SendingState::Sent, SendingState::Failed, SendingState::Dropped]))
        .filter(AlertSending::created_at.lt(now - KEPT_HOURS.hours()))
        .get()
        .await?;
    let kept = last_words_to_keep(&old).await?;
    let forgotten: Vec<u64> = old
        .iter()
        .map(|sending| sending.id)
        .filter(|id| !kept.contains(id))
        .collect();

    for ids in forgotten.chunks(500) {
        AlertSending::query()
            .filter(AlertSending::id.is_in(ids.to_vec()))
            .delete()
            .await?;
    }

    Ok(())
}

async fn last_words_to_keep(old: &[AlertSending]) -> laravel::Result<BTreeSet<u64>> {
    let monitors: BTreeSet<u64> = old.iter().flat_map(monitors_of).collect();
    let heard = sendings_about(&monitors).await?;
    let mut last = BTreeMap::new();
    for sending in heard.iter().filter(|sending| sending.state == SendingState::Sent) {
        for id in monitors_of(sending) {
            last.insert((sending.notification_channel_id, id), sending.id);
        }
    }

    let old_ids: BTreeSet<u64> = old.iter().map(|sending| sending.id).collect();
    let by_id: HashMap<u64, &AlertSending> = heard.iter().map(|sending| (sending.id, sending)).collect();
    let mut kept: BTreeSet<u64> = last
        .values()
        .copied()
        .filter(|id| old_ids.contains(id) && by_id.get(id).is_some_and(|sending| tells_down(sending)))
        .collect();

    loop {
        let mut added = false;
        let named: Vec<(u64, u64)> = kept
            .iter()
            .filter_map(|id| by_id.get(id).copied())
            .flat_map(|sending| monitors_of(sending).map(move |monitor| (sending.notification_channel_id, monitor)))
            .collect();
        for key in named {
            if let Some(id) = last.get(&key)
                && old_ids.contains(id)
            {
                added |= kept.insert(*id);
            }
        }
        if !added {
            break;
        }
    }

    Ok(kept)
}

fn monitors_of(sending: &AlertSending) -> impl Iterator<Item = u64> + '_ {
    sending.subjects.iter().filter_map(|text| match Subject::parse(text) {
        Some(Subject::Monitor(id)) => Some(id),
        _ => None,
    })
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
            .filter_map(|id| graph.find::<Client>(id))
            .map(|client| client.name.clone())
            .collect();
    }

    alert
}
