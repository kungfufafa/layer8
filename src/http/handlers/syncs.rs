use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::refresh_inventory;
use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{EntityKey, GraphSetting, SshKey};
use crate::sources::ObservedHost;

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::visible().await?;

    Ok(inertia::render(
        "Syncs/Index",
        props! {
            "accounts" => accounts(&graph),
            "connections" => &graph.connections,
            ssh_key => inertia::optional(SshKey::current),
            "differences" => graph.compare().differences,
            "auto_apply_sync" => GraphSetting::flag("auto_apply_sync", true).await?,
            "directory" => graph.directory(),
        },
    ))
}

/// The linked accounts, each with how much was read from it.
pub fn accounts(graph: &Graph) -> Vec<Value> {
    graph
        .accounts
        .iter()
        .map(|account| {
            let observation = &account.observation;
            let edge = observation.edge.clone().unwrap_or_default();
            let gateway = observation.gateway.clone().unwrap_or_default();
            let hosts = &observation.hosts;
            // A cluster consists of several servers...
            let servers_of = |host: &ObservedHost| host.nodes.as_ref().map_or(1, Vec::len);

            json!({
                "id": account.id,
                "source": account.source,
                "name": account.name,
                "address": account.address,
                "provider": graph.provider_of(account).map(EntityKey::from),
                "synced_at": account.synced_at,
                "failure": account.failure,
                "domains": observation.domains.len(),
                "records": observation.domains.iter().flat_map(|domain| &domain.records).flatten().count(),
                "servers": observation.servers.len() + hosts.iter().map(servers_of).sum::<usize>(),
                "subscriptions": observation.subscriptions.len(),
                "tunnels": edge.tunnels.len(),
                "programs": edge.programs.len(),
                "resources": edge.stores.iter().map(|store| store.resources.len()).sum::<usize>(),
                "forwards": (!gateway.hides_forwards).then_some(gateway.forwards.len()),
                "firewall_rules": gateway.firewall.as_ref().map(Vec::len),
                "apps": hosts.iter().map(|host| host.found.workloads.len()).sum::<usize>(),
                "left_out": gateway.left_out,
                "unread": edge.unread,
            })
        })
        .collect()
}

pub async fn store() -> laravel::Result<Redirect> {
    refresh_inventory().await?;

    toast(&lang::get!("Everything was checked."))
}
