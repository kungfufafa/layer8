use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("outages", "tracks_delivery").await? {
        return Ok(());
    }

    tx.schema()
        .alter("outages", |table| {
            table.boolean("tracks_delivery").default(false);
        })
        .await
}
