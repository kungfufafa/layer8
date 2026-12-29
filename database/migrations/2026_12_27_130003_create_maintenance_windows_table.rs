use laravel::db::Transaction;

/// A window belongs to a client, a project, or a server, and goes with it. One without any is for everything.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("maintenance_windows").await?;

    tx.schema()
        .create("maintenance_windows", |table| {
            table.id();
            for target in ["client_id", "project_id", "compute_node_id"] {
                table.foreign_id(target).nullable().constrained().cascade_on_delete();
            }
            table.timestamp_tz("starts_at");
            table.timestamp_tz("ends_at").index();
            table.text("reason");
            table.foreign_id("user_id").nullable().constrained().null_on_delete();
            table.timestamp_tz("created_at");
        })
        .await
}
