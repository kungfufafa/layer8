use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("hops", |table| {
            entity(table);
            table.text("name");
            table.enumeration("category", ["forwarding", "proxy"]);
            table.text("kind").default("");
            table.enumeration("tls_mode", ["terminate", "passthrough", "reencrypt"]).nullable();
            table.text("config_location").nullable();
            table.text("managed_by").nullable();
        })
        .await?;

    tx.schema()
        .create("hop_listeners", |table| {
            entity(table);
            table.foreign_id("hop_id").constrained().cascade_on_delete();
            table.foreign_id("ip_id").nullable().constrained().null_on_delete();
            table.integer("port").nullable();
            table.text("protocol").default("tcp");

            table.index("hop_id");
            table.index("ip_id");
        })
        .await?;

    tx.schema()
        .create("hop_rules", |table| {
            entity(table);
            table.foreign_id("listener_id").references("hop_listeners").cascade_on_delete();
            table.text("match_host").nullable();
            table.text("match_path").nullable();
            table.foreign_id("target_hop_id").nullable().references("hops").null_on_delete();
            table.foreign_id("target_workload_id").nullable().references("workloads").null_on_delete();
            table.integer("target_port").nullable();

            table.index("listener_id");
            table.index("target_hop_id");
            table.index("target_workload_id");
        })
        .await?;

    tx.schema()
        .create("certificates", |table| {
            entity(table);
            table.foreign_id("listener_id").references("hop_listeners").cascade_on_delete();
            table.text("hostnames").default("");
            table.text("issuer").nullable();
            table.boolean("auto_renew").nullable();
            table.text("auto_renew_method").nullable();

            table.index("listener_id");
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
