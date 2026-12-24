use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("mail_checks", |table| {
            table.id();
            table.foreign_id("domain_id").unique().constrained().cascade_on_delete();
            table.jsonb("records").default("{}");
            table.timestamp_tz("checked_at");
        })
        .await
}
