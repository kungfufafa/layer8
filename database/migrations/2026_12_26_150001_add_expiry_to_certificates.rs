use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_column("certificates", "expires_at").await? {
        return Ok(());
    }

    tx.schema()
        .alter("certificates", |table| {
            table.date("expires_at").nullable();
        })
        .await
}
