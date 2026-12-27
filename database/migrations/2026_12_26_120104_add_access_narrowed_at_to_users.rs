use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep a column that a failed run added...
    if tx.schema().has_column("users", "access_narrowed_at").await? {
        return Ok(());
    }

    tx.schema()
        .alter("users", |table| {
            table.timestamp("access_narrowed_at").nullable();
        })
        .await
}
