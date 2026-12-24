use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("linked_accounts", |table| {
            table.id();
            table.enumeration("source", ["cloudflare", "hostinger"]);
            table.string("name").unique();
            table.text("token");
            table
                .foreign_id("provider_id")
                .nullable()
                .references("provider_accounts")
                .null_on_delete();
            table.jsonb("observation").default("{}");
            table.timestamp_tz("synced_at").nullable();
            table
                .enumeration("failure", ["unauthorized", "unreachable", "unexpected"])
                .nullable();
        })
        .await?;

    tx.schema()
        .create("ignored_differences", |table| {
            table.id();
            table.string("key").unique();
        })
        .await
}
