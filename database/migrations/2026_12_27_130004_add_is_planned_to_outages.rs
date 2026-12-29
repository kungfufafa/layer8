use laravel::db::Transaction;

/// An outage that began in a maintenance window is planned. Every outage from before wasn't.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("outages", "is_planned").await? {
        return Ok(());
    }

    tx.schema()
        .alter("outages", |table| {
            table.boolean("is_planned").default(false);
        })
        .await
}
