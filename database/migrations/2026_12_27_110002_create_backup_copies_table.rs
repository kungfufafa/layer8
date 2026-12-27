use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("backup_copies").await?;

    tx.schema()
        .create("backup_copies", |table| {
            table.id();
            table.foreign_id("backup_id").nullable().constrained().cascade_on_delete();
            // The migration of another track that makes `self_backups` drops it first, which a foreign key stops.
            table.foreign_id("self_backup_id").nullable();
            table.foreign_id("backup_plan_id").nullable();
            table.foreign_id("backup_destination_id").constrained().cascade_on_delete();
            table.foreign_id("encryption_key_id").nullable();
            table.enumeration("status", ["waiting", "running", "succeeded", "failed"]);
            table.integer("tries").default(0);
            table.text("failure").nullable();
            table.timestamp_tz("retry_at").nullable();
            table.timestamp_tz("started_at").nullable();
            table.timestamp_tz("finished_at").nullable();
            table.timestamp_tz("created_at");

            table.unique(["backup_id"]);
            table.unique(["self_backup_id"]);
            table.index(["backup_plan_id", "status"]);
            table.index(["status", "retry_at"]);
        })
        .await
}
