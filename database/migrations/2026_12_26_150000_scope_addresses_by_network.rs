use std::collections::HashMap;
use std::net::IpAddr;

use laravel::db::{self, Transaction, col, values};

/// A private address is only unique in its network, or without one at the client of its project, so that two
/// clients can both use 10.0.0.5. Every other address stays unique everywhere. A NULL is never equal to
/// another one in a unique index, so the network is a column of its own with 0 for none, and so is the client
/// with 0 for nobody. A NULL client leaves an address open while another one is where it belongs, which no
/// address was before.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_column("ips", "network_scope").await? {
        tx.schema()
            .alter("ips", |table| {
                table.big_integer("network_scope").default(0);
            })
            .await?;
    }

    if !tx.schema().has_column("ips", "client_scope").await? {
        tx.schema()
            .alter("ips", |table| {
                table.big_integer("client_scope").nullable();
            })
            .await?;
    }

    let projects: HashMap<u64, u64> = db::table("projects").select(["id", "client_id"]).get().await?.into_iter().collect();
    let mut clients: HashMap<u64, u64> = HashMap::new();
    let links: Vec<(u64, u64)> = db::table("relations")
        .select(["from_id", "to_id"])
        .filter(col("rel_type").eq("belongs_to_project") & col("from_type").eq("ip") & col("to_type").eq("project"))
        .get()
        .await?;
    for (ip, project) in links {
        if let Some(&client) = projects.get(&project) {
            clients.entry(ip).and_modify(|first| *first = client.min(*first)).or_insert(client);
        }
    }

    let addresses: Vec<(u64, String, Option<u64>)> = db::table("ips")
        .select(["id", "address", "network_id"])
        .get()
        .await?;

    for (id, address, network_id) in addresses {
        let (network, client) = address_scope(&address, network_id, clients.get(&id).copied());

        db::table("ips")
            .filter(col("id").eq(id))
            .update(values! { network_scope: network, client_scope: client })
            .await?;
    }

    if tx.schema().has_unique("ips", "ips_address_unique").await? {
        tx.schema().alter("ips", |table| table.drop_unique(["address"])).await?;
    }

    if !tx
        .schema()
        .has_unique("ips", "ips_address_network_scope_client_scope_unique")
        .await?
    {
        tx.schema()
            .alter("ips", |table| {
                table.unique(["address", "network_scope", "client_scope"]);
            })
            .await?;
    }

    // Each change of an address looks for the open ones, which may take the place it leaves...
    if !tx.schema().has_index("ips", "ips_client_scope_index").await? {
        tx.schema()
            .alter("ips", |table| {
                table.index(["client_scope"]);
            })
            .await?;
    }

    Ok(())
}

/// The rule as it was when this migration was written, so that a later change of the one in the models doesn't
/// change what the upgrade does.
fn address_scope(address: &str, network_id: Option<u64>, client_id: Option<u64>) -> (u64, u64) {
    match network_id {
        _ if is_public(address) => (0, 0),
        Some(network) => (network, 0),
        None => (0, client_id.unwrap_or(0)),
    }
}

fn is_public(address: &str) -> bool {
    match address.parse().map(|address: IpAddr| address.to_canonical()) {
        Ok(IpAddr::V4(address)) => {
            let is_shared = matches!(address.octets(), [100, 64..128, ..]);

            !(address.is_private() || address.is_loopback() || address.is_link_local() || is_shared)
        }
        Ok(IpAddr::V6(address)) => {
            !(address.is_unique_local() || address.is_loopback() || address.is_unicast_link_local())
        }
        Err(_) => false,
    }
}
