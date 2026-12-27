use laravel::auth::Authenticated;
use laravel::inertia::{self, Page, props};
use serde_json::{Value, json};

use crate::graph::{Graph, Target, Windows, admin_problems, muted_marks};
use crate::http::handlers::maintenance_windows::shown;
use crate::models::{AiConnection, BackupDestination, Clearance, EntityType, NotificationChannel, Role, User};

/// The first page: what needs attention, how things are going, and what isn't set up yet.
pub async fn index(Authenticated(user): Authenticated<User>) -> laravel::Result<Page> {
    let graph = Graph::visible_with_ages().await?;
    let problems = graph.problems(&graph.paths());
    let admin_problems = match user.role {
        Role::Admin => admin_problems(&graph).await?,
        Role::Editor | Role::Viewer => Vec::new(),
    };
    let interruptions = graph.interruptions();
    let muted = muted_marks(&problems, &admin_problems, &interruptions).await?;
    let access = Clearance::current()?;
    let now = laravel::now().timestamp();
    let windows = Windows::open_at(now).await?;
    let open_windows: Vec<Value> = match windows.is_empty() {
        true => Vec::new(),
        false => {
            let whole = Graph::as_found().await?;
            windows
                .iter()
                .filter_map(|window| shown(&graph, &whole, &windows, &access, &user, window))
                .collect()
        }
    };
    let monitors: Vec<Value> = graph
        .targets()
        .iter()
        .map(|Target { monitor, entity, .. }| {
            json!({
                "entity": entity,
                "status": monitor.status,
                "is_paused": monitor.is_paused,
                "checked_at": monitor.checked_at,
            })
        })
        .collect();
    let backed_up: Vec<_> = graph
        .backup_plans
        .iter()
        .map(|plan| EntityType::DataStore.key(plan.data_store_id))
        .collect();

    Ok(inertia::render(
        "Home",
        props! {
            problems,
            admin_problems,
            interruptions,
            muted,
            open_windows,
            now,
            monitors,
            backed_up,
            "renewals" => renewals(&graph),
            "sync" => sync(&graph),
            "setup" => setup(&graph).await?,
            "directory" => graph.directory(),
        },
    ))
}

/// The subscriptions that someone has to renew soon, with the first one to end at the top.
fn renewals(graph: &Graph) -> Vec<Value> {
    let mut ending: Vec<_> = graph
        .running_subscriptions()
        .filter_map(|subscription| Some((graph.days_left_to_renew(subscription)?, subscription)))
        .collect();
    ending.sort_by_key(|(days, _)| *days);

    ending
        .into_iter()
        .map(|(days, subscription)| {
            json!({ "id": subscription.id, "label": graph.label(subscription.into()), "days_left": days })
        })
        .collect()
}

/// Whether the linked accounts and servers could be read, and what they say that isn't settled yet. The one
/// that was read the longest ago counts, so that the others don't hide it.
fn sync(graph: &Graph) -> Value {
    let accounts = graph
        .accounts
        .iter()
        .map(|account| (account.synced_at, account.failure));
    let servers = graph
        .connections
        .iter()
        .filter(|connection| !graph.is_decommissioned(EntityType::ComputeNode.key(connection.compute_node_id)))
        .map(|connection| (connection.read_at, connection.failure));
    let reads: Vec<_> = accounts.chain(servers).collect();
    let differences = graph.compare().differences;

    json!({
        "sources": reads.len(),
        "failures": reads.iter().filter(|(_, failure)| failure.is_some()).count(),
        "checked_at": reads.iter().map(|(at, _)| *at).min().flatten(),
        "differences": differences.iter().filter(|difference| difference.ignored_id.is_none()).count(),
    })
}

async fn setup(graph: &Graph) -> laravel::Result<Value> {
    Ok(json!({
        "account": !graph.accounts.is_empty(),
        "server": !graph.connections.is_empty(),
        "telegram": NotificationChannel::query().exists().await?,
        "storage": BackupDestination::query().exists().await?,
        "backup": !graph.backup_plans.is_empty(),
        "ai": AiConnection::query().exists().await?,
    }))
}
