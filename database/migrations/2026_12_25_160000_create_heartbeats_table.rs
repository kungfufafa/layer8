use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("heartbeats", |table| {
            table.id();
            table.string("process").unique();
            table.timestamp_tz("running_since");
            table.timestamp_tz("beat_at");
        })
        .await
}
