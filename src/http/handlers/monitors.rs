pub mod check;
pub mod pause;

use laravel::db::{self, AssertSqlSafe, Driver, col};
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::time::Timestamp;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::actions::held_until;
use crate::graph::{Graph, Target};
use crate::http::inventory::toast;
use crate::models::{
    AlertSending, Clearance, EntityKey, Monitor, NotificationChannel, Outage, Process, SendingState, start_of_hour,
};
use crate::support::urls;

const HOURS: i64 = 24;
const DAYS: i64 = 30;

/// How many outages of a monitor are listed.
const SHOWN: usize = 20;

#[laravel::input]
#[validate(authenticated)]
pub struct NewMonitorInput {
    #[validate(max_length(100), label = "name")]
    name: String,
    #[validate(max_length(500), label = "address")]
    address: String,
}

#[laravel::input]
#[validate(authenticated)]
pub struct MonitorInput {
    #[validate(max_length(100), label = "name")]
    name: Option<String>,
    /// Left out to go by the inventory.
    #[validate(max_length(500), label = "address")]
    address: Option<String>,
}

/// The checks of one monitor within one of the latest hours or days, counted back from now.
#[derive(db::FromRow)]
struct Period {
    monitor_id: u64,
    ago: i64,
    checks: i64,
    failures: i64,
    response_ms: i64,
}

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;
    let hours = periods(3600, HOURS).await?;
    let days = periods(86400, DAYS).await?;
    let outages = Outage::query().latest(Outage::started_at).get().await?;
    let monitors: Vec<Value> = graph
        .targets()
        .iter()
        .map(
            |Target {
                 monitor,
                 name,
                 entity,
                 place,
                 ..
             }| {
                let own = outages.iter().filter(|outage| outage.monitor_id == monitor.id);
                let links = entity
                    .or_else(|| graph.watched_by(monitor))
                    .map(|key| graph.operational_links(key))
                    .unwrap_or_default();
                let mut item = json!(monitor);
                item["name"] = json!(name);
                item["entity"] = json!(entity);
                item["place"] = json!(place);
                item["runbook_url"] = json!(links.runbook_url);
                item["incident_url"] = json!(links.incident_url);
                item["changeable"] = json!(graph.watched_by(monitor).is_none_or(|key| graph.may_change(key)));
                item["hours"] = json!(timeline(&hours, monitor.id, HOURS));
                item["days"] = json!(timeline(&days, monitor.id, DAYS));
                item["outages"] = json!(own.take(SHOWN).collect::<Vec<_>>());

                item
            },
        )
        .collect();
    // Where alerts go is the same for every client, so someone with limits isn't shown it...
    let channels = match graph.sees_everything() {
        true => {
            with_retries(
                NotificationChannel::query()
                    .order_by(NotificationChannel::name)
                    .get()
                    .await?,
            )
            .await?
        }
        false => Vec::new(),
    };

    Ok(inertia::render(
        "Monitors/Index",
        props! {
            monitors,
            channels,
            "can_email" => laravel::config().mail.default != "log",
            "checked_at" => watched_until(&graph),
            "directory" => graph.directory(),
        },
    ))
}

/// When everything was last checked. While the scheduler is known to have stopped, that is no later than its last
/// sign of life, or than when the others began to run without it, because a check that someone asked for says
/// nothing about the rest.
fn watched_until(graph: &Graph) -> Option<Timestamp> {
    let checked_at = graph.monitors.iter().filter_map(|monitor| monitor.checked_at).max()?;
    let heartbeats = &graph.heartbeats;
    if !Process::stopped(heartbeats).contains(&Process::Scheduler) {
        return Some(checked_at);
    }
    let stopped_at = match heartbeats
        .iter()
        .find(|heartbeat| heartbeat.process == Process::Scheduler)
    {
        Some(heartbeat) => Some(heartbeat.beat_at),
        None => heartbeats
            .iter()
            .filter(|heartbeat| heartbeat.is_recent())
            .map(|heartbeat| heartbeat.running_since)
            .min(),
    };

    Some(stopped_at.map_or(checked_at, |stopped_at| checked_at.min(stopped_at)))
}

/// The channels, each with whether anything waits for it, and when it's tried again after it failed, which is no
/// sooner than the window that holds it back ends.
async fn with_retries(channels: Vec<NotificationChannel>) -> laravel::Result<Vec<Value>> {
    let waiting = AlertSending::query()
        .filter(AlertSending::state.is_in([SendingState::Queued, SendingState::Sending]))
        .get()
        .await?;
    let held = held_until(&waiting, laravel::now().timestamp()).await?;

    Ok(channels
        .into_iter()
        .map(|channel| {
            let theirs: Vec<&AlertSending> = waiting
                .iter()
                .filter(|sending| sending.notification_channel_id == channel.id)
                .collect();
            let retry_at = theirs
                .iter()
                .filter(|sending| sending.state == SendingState::Queued && sending.attempts > 0)
                .map(|sending| {
                    held.get(&sending.id)
                        .map_or(sending.next_try_at, |until| sending.next_try_at.max(*until))
                })
                .min();
            let mut shown = json!(channel);
            shown["is_waiting"] = json!(!theirs.is_empty());
            shown["retry_at"] = json!(retry_at);

            shown
        })
        .collect())
}

pub async fn store(Valid(input): Valid<NewMonitorInput>) -> laravel::Result<Redirect> {
    let address = address(&input.address)?;
    if !Clearance::current()?.sees_every_client() {
        own_subdomain(&address).await?;
    }
    let monitor = create!(Monitor {
        name: &input.name,
        address,
    })
    .await?;

    toast(&lang::get!(
        ":name is being watched.",
        name = monitor.name.unwrap_or_default()
    ))
}

pub async fn update(mut monitor: Monitor, Valid(input): Valid<MonitorInput>) -> laravel::Result<Redirect> {
    let address = input.address.as_deref().map(address).transpose()?;
    if let Some(address) = &address
        && !Clearance::current()?.sees_every_client()
    {
        own_subdomain(address).await?;
    }

    if monitor.entity().is_none() {
        let (Some(name), true) = (input.name, address.is_some()) else {
            invalid!(address => lang::get!("The :attribute field is required.", attribute = lang::get!("address")));
        };
        update!(monitor { name }).await?;
    }

    if address != monitor.address {
        update!(monitor { address }).await?;
        monitor.start_over().await?;
    }

    toast(&lang::get!("The check was updated."))
}

/// Removes an address that someone added. What's in the inventory can only be paused, because it
/// would be added again.
pub async fn destroy(monitor: Monitor) -> laravel::Result<Redirect> {
    if monitor.entity().is_some() {
        return Err(laravel::abort(404));
    }

    let name = monitor.name.clone().unwrap_or_default();
    monitor.delete().await?;

    toast(&lang::get!(":name isn't watched anymore.", name = name))
}

/// Someone with limits only watches their own subdomains, which they name by their address. Their check
/// is about that subdomain by its address alone, like an admin's, beside the one that the job adds...
async fn own_subdomain(address: &str) -> laravel::Result<()> {
    let graph = Graph::visible().await?;
    let host = urls::host_of(address);
    let subdomain = graph.subdomains.iter().find(|subdomain| {
        host.as_deref()
            .is_some_and(|host| subdomain.hostname.eq_ignore_ascii_case(host))
            && graph.may_change(EntityKey::from(*subdomain))
    });

    if subdomain.is_none() {
        invalid!(address => lang::get!("Enter the address of one of your subdomains."));
    }

    Ok(())
}

fn address(text: &str) -> laravel::Result<String> {
    match urls::reachable(text) {
        Some(address) => Ok(address),
        None => {
            invalid!(address => lang::get!("Enter an address such as https://app.example.com/health or 192.0.2.10:5432."))
        }
    }
}

async fn periods(seconds: i64, count: i64) -> laravel::Result<Vec<Period>> {
    let latest = start_of_hour(laravel::now().timestamp())?;
    let start = latest - (seconds * count).seconds();
    let now = latest.as_second();
    // Every database counts seconds and divides whole numbers in its own way...
    let ago = match db::default_connection()?.driver() {
        Driver::Postgres => format!("({now} - extract(epoch FROM hour)::bigint) / {seconds}"),
        Driver::MySql | Driver::MariaDb => {
            format!("({now} - timestampdiff(SECOND, '1970-01-01', hour)) DIV {seconds}")
        }
        Driver::Sqlite => format!("({now} - unixepoch(hour)) / {seconds}"),
    };
    let ago = db::raw!(AssertSqlSafe(ago));

    db::table("monitor_hours")
        .select((
            "monitor_id",
            ago.clone().alias("ago"),
            col("checks").sum().alias("checks"),
            col("failures").sum().alias("failures"),
            col("response_ms").sum().alias("response_ms"),
        ))
        .filter(col("hour").gt(start))
        .group_by([db::raw!("monitor_id"), ago])
        .get()
        .await
}

/// The periods of a monitor from the oldest to the latest, with `None` for when it wasn't checked.
fn timeline(periods: &[Period], monitor_id: u64, count: i64) -> Vec<Option<Value>> {
    (0..count)
        .rev()
        .map(|ago| {
            let period = periods
                .iter()
                .find(|period| period.monitor_id == monitor_id && period.ago == ago)?;
            let answers = period.checks - period.failures;

            Some(json!({
                "checks": period.checks,
                "failures": period.failures,
                "response_ms": (answers > 0).then(|| period.response_ms / answers.max(1)),
            }))
        })
        .collect()
}
