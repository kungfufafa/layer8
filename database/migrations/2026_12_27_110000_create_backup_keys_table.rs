use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("backup_keys").await?;

    tx.schema()
        .create("backup_keys", |table| {
            table.id();
            table.foreign_id("backup_destination_id").constrained().cascade_on_delete();
            table.text("secret");
            table.text("fingerprint");
            table.timestamp_tz("created_at");
        })
        .await
}
