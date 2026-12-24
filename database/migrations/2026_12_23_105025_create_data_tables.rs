use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("data_stores", |table| {
            entity(table);
            table.text("name");
            table.text("category").default("server");
            table.text("kind").default("");
            table.text("backup_schedule").nullable();
            table.text("backup_target").nullable();
            table.date("last_restore_test").nullable();
        })
        .await?;

    tx.schema()
        .create("data_resources", |table| {
            entity(table);
            table.foreign_id("store_id").references("data_stores").cascade_on_delete();
            table.text("name");
            table.text("kind");

            table.index("store_id");
        })
        .await?;

    tx.schema()
        .create("external_services", |table| {
            entity(table);
            table.text("name");
            table.text("kind").default("");
        })
        .await?;

    tx.schema()
        .create("policies", |table| {
            entity(table);
            table.text("name");
            table.text("category");
            table.text("kind").default("");
        })
        .await?;

    tx.schema()
        .create("policy_attachments", |table| {
            table.id();
            table.foreign_id("policy_id").constrained().cascade_on_delete();
            table.enumeration("target_type", ENTITY_TYPES);
            table.big_integer("target_id");

            table.unique(["policy_id", "target_type", "target_id"]);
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

const ENTITY_TYPES: [&str; 24] = [
    "domain", "subdomain", "dns_record", "ip", "network", "hop", "hop_listener", "hop_rule",
    "certificate", "compute_node", "app", "deployment", "workload", "data_store", "data_resource",
    "external_service", "policy", "provider", "subscription", "client", "project", "environment",
    "team", "person",
];
