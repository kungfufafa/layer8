use laravel::db::Transaction;

/// Copies of files from one storage to another, which someone asked for and the queue of copies runs.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("storage_transfers").await?;

    tx.schema()
        .create("storage_transfers", |table| {
            table.id();
            table.foreign_id("user_id").nullable().references("users").null_on_delete();
            table
                .foreign_id("source_destination_id")
                .nullable()
                .references("backup_destinations")
                .null_on_delete();
            table
                .foreign_id("target_destination_id")
                .nullable()
                .references("backup_destinations")
                .null_on_delete();
            table.string("source_name");
            table.string("target_name");
            table.text("source_path");
            table.text("target_folder");
            table.boolean("is_folder").default(false);
            table.boolean("replaces").default(false);
            table.enumeration("status", ["waiting", "running", "succeeded", "failed", "cancelled"]);
            table.integer("tries").default(0);
            table.timestamp_tz("cancel_requested_at").nullable();
            table.big_integer("bytes_done").default(0);
            table.big_integer("bytes_total").nullable();
            table.big_integer("files_done").default(0);
            table.big_integer("files_total").nullable();
            table.big_integer("files_skipped").default(0);
            table.big_integer("speed").default(0);
            table.string("failure_code").length(32).nullable();
            table.text("failure").nullable();
            table.jsonb("left_out").default("[]");
            table.big_integer("left_out_count").default(0);
            table.timestamp_tz("created_at");
            table.timestamp_tz("started_at").nullable();
            table.timestamp_tz("beat_at").nullable();
            table.timestamp_tz("finished_at").nullable();

            table.index(["status"]);
            table.index(["user_id"]);
        })
        .await
}
