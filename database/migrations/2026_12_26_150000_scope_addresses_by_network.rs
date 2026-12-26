use laravel::db::{self, Transaction, col, values};

use crate::models::network_scope;

/// A private address is only unique in its network, so that two clients can both use 10.0.0.5. Every other
/// address stays unique everywhere. A NULL is never equal to another one in a unique index, so the
/// network that an address is unique in is a column of its own, with 0 for everywhere...
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_column("ips", "network_scope").await? {
        tx.schema()
            .alter("ips", |table| {
                table.big_integer("network_scope").default(0);
            })
            .await?;
    }

    let addresses: Vec<(u64, String, Option<u64>)> = db::table("ips")
        .select(["id", "address", "network_id"])
        .filter(col("network_id").is_not_null())
        .get()
        .await?;

    for (id, address, network_id) in addresses {
        db::table("ips")
            .filter(col("id").eq(id))
            .update(values! { network_scope: network_scope(&address, network_id) })
            .await?;
    }

    if tx.schema().has_unique("ips", "ips_address_unique").await? {
        tx.schema().alter("ips", |table| table.drop_unique(["address"])).await?;
    }

    if !tx.schema().has_unique("ips", "ips_address_network_scope_unique").await? {
        tx.schema()
            .alter("ips", |table| {
                table.unique(["address", "network_scope"]);
            })
            .await?;
    }

    Ok(())
}
