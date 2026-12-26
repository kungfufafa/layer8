use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL keeps a created table when what comes after it fails...
    if tx.schema().has_table("self_backup_plans").await? {
        return Ok(());
    }

    tx.schema()
        .create("self_backup_plans", |table| {
            table.id();
            table.foreign_id("backup_destination_id").constrained();
            table.enumeration("frequency", ["hourly", "daily", "weekly"]);
            table.integer("hour");
            table.text("timezone");
            table.integer("keep_days");
        })
        .await
}
