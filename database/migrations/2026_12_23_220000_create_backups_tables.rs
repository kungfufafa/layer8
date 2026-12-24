use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("backup_destinations", |table| {
            table.id();
            table.string("name").unique();
            table.enumeration("kind", ["drive", "s3", "sftp", "ftp", "other"]);
            table.jsonb("settings").default("{}");
            table.text("config");
            table.text("folder").default("");
            table.timestamp_tz("checked_at").nullable();
            table.text("failure").nullable();
        })
        .await?;

    tx.schema()
        .create("backup_plans", |table| {
            table.id();
            table
                .foreign_id("data_store_id")
                .unique()
                .constrained()
                .cascade_on_delete();
            table.foreign_id("compute_node_id").constrained().cascade_on_delete();
            table.foreign_id("backup_destination_id").constrained();
            table.enumeration("engine", ["postgres", "mysql"]);
            table.text("container").nullable();
            table.enumeration("frequency", ["hourly", "daily", "weekly"]);
            table.integer("hour");
            table.text("timezone");
            table.integer("keep_days");
            table.boolean("tests_restores").default(true);
        })
        .await?;

    tx.schema()
        .create("backups", |table| {
            table.id();
            table.foreign_id("backup_plan_id").constrained().cascade_on_delete();
            table.foreign_id("backup_destination_id").constrained().cascade_on_delete();
            table.enumeration("status", ["running", "succeeded", "failed"]);
            table.jsonb("files").default("[]");
            table.text("failure").nullable();
            table.timestamp_tz("started_at");
            table.timestamp_tz("finished_at").nullable();
            table.boolean("is_testing").default(false);
            table.timestamp_tz("tested_at").nullable();
            table.text("test_failure").nullable();

            table.index(["backup_plan_id", "started_at"]);
        })
        .await
}
