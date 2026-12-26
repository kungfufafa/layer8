use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL keeps a created table when what comes after it fails...
    if tx.schema().has_table("self_backups").await? {
        return Ok(());
    }

    tx.schema()
        .create("self_backups", |table| {
            table.id();
            table.foreign_id("backup_destination_id").constrained().cascade_on_delete();
            table.enumeration("status", ["running", "succeeded", "failed"]);
            table.text("path").nullable();
            table.big_integer("size").nullable();
            table.text("key_fingerprint");
            table.text("failure").nullable();
            table.timestamp_tz("started_at");
            table.timestamp_tz("finished_at").nullable();
        })
        .await
}
