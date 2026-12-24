use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    let failures = ["unauthorized", "unreachable", "untrusted", "unexpected"];

    tx.schema()
        .alter("linked_accounts", |table| {
            table
                .enumeration("source", ["cloudflare", "hostinger", "proxmox"])
                .change();
            table.enumeration("failure", failures).nullable().change();
            table.text("address").nullable();
            table.text("fingerprint").nullable();
        })
        .await?;

    tx.schema()
        .alter("compute_nodes", |table| {
            table.text("provider_ref").nullable();
        })
        .await?;

    tx.schema()
        .create("ssh_keys", |table| {
            table.id();
            table.string("name").unique();
            table.text("public_key");
            table.text("private_key");
        })
        .await?;

    tx.schema()
        .create("server_connections", |table| {
            table.id();
            table
                .foreign_id("compute_node_id")
                .unique()
                .constrained()
                .cascade_on_delete();
            table.text("host");
            table.integer("port");
            table.text("username");
            table.text("host_key").default("");
            table.jsonb("specs").default("{}");
            table.timestamp_tz("read_at").nullable();
            table.enumeration("failure", failures).nullable();
        })
        .await
}
