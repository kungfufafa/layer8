use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("networks", |table| {
            entity(table);
            table.text("name");
            table.text("cidr").nullable();
            table.text("gateway").nullable();
            table.text("vlan").nullable();
        })
        .await?;

    tx.schema()
        .create("ips", |table| {
            entity(table);
            table.string("address").unique();
            table.foreign_id("network_id").nullable().constrained().null_on_delete();
            table.enumeration("exposure", ["public", "internal", "partner"]).nullable();

            table.index("network_id");
        })
        .await?;

    tx.schema()
        .create("compute_nodes", |table| {
            entity(table);
            table.text("name");
            table.enumeration("category", ["host", "cluster", "managed_platform"]);
            table.text("kind").default("");
            table.foreign_id("environment_id").nullable().constrained().null_on_delete();
            table.enumeration("host_type", ["vps", "vm", "bare_metal", "cloud_instance", "container_host"]).nullable();
            table.foreign_id("provider_id").nullable().references("provider_accounts").null_on_delete();
            table.text("location").nullable();
            table.text("site").nullable();
            table.enumeration("ownership", ["paid", "self_owned"]).nullable();

            table.index("environment_id");
            table.index("provider_id");
        })
        .await?;

    Ok(())
}

fn entity(table: &mut Blueprint) {
    table.id();
    table.string("slug").unique();
    table
        .enumeration("lifecycle", ["planned", "active", "deprecated", "decommissioned"])
        .default("active");
    table.text("tags").default("");
    table.text("notes").default("");
    table.jsonb("attributes").default("{}");
}
