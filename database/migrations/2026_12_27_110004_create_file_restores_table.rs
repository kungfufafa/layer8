use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB commit every statement, so a run that stopped halfway may have left the table...
    tx.schema().drop_if_exists("file_restores").await?;

    tx.schema()
        .create("file_restores", |table| {
            table.id();
            table.foreign_id("backup_id").constrained().cascade_on_delete();
            table.boolean("from_copy").default(false);
            table.foreign_id("compute_node_id").constrained().cascade_on_delete();
            table.text("folder");
            table.enumeration("status", ["running", "succeeded", "failed"]);
            table.big_integer("entries").nullable();
            table.text("failure").nullable();
            table.foreign_id("user_id").nullable().constrained().null_on_delete();
            table.timestamp_tz("started_at");
            table.timestamp_tz("finished_at").nullable();

            table.index(["backup_id", "started_at"]);
        })
        .await
}
