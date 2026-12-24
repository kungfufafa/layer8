use laravel::inertia::{self, Page, props};
use laravel::lang;
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::actions::refresh_inventory;
use crate::graph::Graph;
use crate::http::inventory::toast;
use crate::models::{EntityKey, GraphSetting, SshKey};

pub async fn index() -> laravel::Result<Page> {
    let graph = Graph::load().await?;
    let accounts: Vec<Value> = graph
        .accounts
        .iter()
        .map(|account| {
            let observation = &account.observation;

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
                "servers": observation.servers.len(),
                "subscriptions": observation.subscriptions.len(),
            })
        })
        .collect();

    Ok(inertia::render(
        "Syncs/Index",
        props! {
            accounts,
            "connections" => &graph.connections,
            ssh_key => inertia::optional(SshKey::current),
            "differences" => graph.compare().differences,
            "auto_apply_sync" => GraphSetting::flag("auto_apply_sync", true).await?,
            "directory" => graph.directory(),
        },
    ))
}

pub async fn store() -> laravel::Result<Redirect> {
    refresh_inventory().await?;

    toast(&lang::get!("Everything was checked."))
}
