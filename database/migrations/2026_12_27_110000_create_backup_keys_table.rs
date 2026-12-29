use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("backup_keys").await?;

    tx.schema()
        .create("backup_keys", |table| {
            table.id();
            // A key outlives its storage, for the files that it encrypted there.
            table.foreign_id("backup_destination_id");
            table.text("storage_name").nullable();
            table.text("secret");
            table.text("fingerprint");
            table.timestamp_tz("created_at");

            table.index(["backup_destination_id"]);
        })
        .await
}
