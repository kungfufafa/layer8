use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("domains", |table| {
            entity(table);
            table.string("name").unique();
            table.text("auto_renew_method").nullable();
            table.text("nameservers").nullable();
            table.text("owner").nullable();
        })
        .await?;

    tx.schema()
        .create("subdomains", |table| {
            entity(table);
            table.string("hostname").unique();
            table.foreign_id("domain_id").nullable().constrained().null_on_delete();

            table.index("domain_id");
        })
        .await?;

    tx.schema()
        .create("dns_records", |table| {
            entity(table);
            table.foreign_id("subdomain_id").constrained().cascade_on_delete();
            table.text("record_type");
            table.text("target");
            table.boolean("proxied").nullable();

            table.index("subdomain_id");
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
