pub mod pause;

use laravel::db;
use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::model::{create, update};
use laravel::prelude::*;
use laravel::validation::invalid;
use serde_json::{Value, json};

use crate::graph::{Graph, Target};
use crate::http::inventory::toast;
use crate::models::{Monitor, NotificationChannel, Outage};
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
    let graph = Graph::load().await?;
    let hours = periods("hour", HOURS).await?;
    let days = periods("day", DAYS).await?;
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
                let mut item = json!(monitor);
                item["name"] = json!(name);
                item["entity"] = json!(entity);
                item["place"] = json!(place);
                item["hours"] = json!(timeline(&hours, monitor.id, HOURS));
                item["days"] = json!(timeline(&days, monitor.id, DAYS));
                item["outages"] = json!(own.take(SHOWN).collect::<Vec<_>>());

                item
            },
        )
        .collect();
    let channels = NotificationChannel::query()
        .order_by(NotificationChannel::name)
        .get()
        .await?;

    Ok(inertia::render(
        "Monitors/Index",
        props! {
            monitors,
            channels,
            "checked_at" => graph.monitors.iter().filter_map(|monitor| monitor.checked_at).max(),
            "directory" => graph.directory(),
        },
    ))
}

pub async fn store(Valid(input): Valid<NewMonitorInput>) -> laravel::Result<Redirect> {
    let monitor = create!(Monitor {
        name: &input.name,
        address: address(&input.address)?,
    })
    .await?;

    toast(&lang::get!(
        ":name is being watched.",
        name = monitor.name.unwrap_or_default()
    ))
}

pub async fn update(mut monitor: Monitor, Valid(input): Valid<MonitorInput>) -> laravel::Result<Redirect> {
    let address = input.address.as_deref().map(address).transpose()?;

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

fn address(text: &str) -> laravel::Result<String> {
    match urls::reachable(text) {
        Some(address) => Ok(address),
        None => {
            invalid!(address => lang::get!("Enter an address such as https://app.example.com/health or 192.0.2.10:5432."))
        }
    }
}

async fn periods(unit: &str, count: i64) -> laravel::Result<Vec<Period>> {
    let now = laravel::now().timestamp();
    let seconds: i64 = if unit == "hour" { 3600 } else { 86400 };
    let start = now - (seconds * count).seconds();

    db::query!(
        "SELECT monitor_id, floor(extract(epoch FROM date_trunc('hour', {now}::timestamptz) - hour) / {seconds}::bigint)::bigint AS ago,
             sum(checks)::bigint AS checks, sum(failures)::bigint AS failures, sum(response_ms)::bigint AS response_ms
         FROM monitor_hours WHERE hour > {start} GROUP BY 1, 2"
    )
    .select_as()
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
