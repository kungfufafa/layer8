use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep a column that a failed run added...
    if tx.schema().has_column("users", "sees_all_clients").await? {
        return Ok(());
    }

    // Everyone who exists keeps seeing every client.
    tx.schema()
        .alter("users", |table| {
            table.boolean("sees_all_clients").default(true);
        })
        .await
}
