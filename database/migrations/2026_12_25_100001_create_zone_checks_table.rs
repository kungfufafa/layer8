use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("zone_checks", |table| {
            table.id();
            table.foreign_id("domain_id").unique().constrained().cascade_on_delete();
            table
                .foreign_id("linked_account_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.jsonb("records").default("[]");
            table.jsonb("dead_ends").default("[]");
            table.timestamp_tz("checked_at");
        })
        .await
}
