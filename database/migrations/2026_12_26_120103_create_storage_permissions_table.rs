use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("storage_permissions").await?;

    // Nobody but the admins may use a storage until an admin gives it to them.
    tx.schema()
        .create("storage_permissions", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("backup_destination_id").constrained().cascade_on_delete();
            table.enumeration("ability", ["view", "manage"]);

            table.unique(["user_id", "backup_destination_id"]);
        })
        .await
}
