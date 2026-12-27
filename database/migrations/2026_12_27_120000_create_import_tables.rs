use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("import_saved_rows").await?;
    tx.schema().drop_if_exists("import_drafts").await?;

    tx.schema()
        .create("import_drafts", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("file_name");
            table.long_text("sheet");
            table.timestamp_tz("working_until").nullable();
            table.timestamp_tz("created_at");

            table.index(["created_at"]);
        })
        .await?;

    tx.schema()
        .create("import_saved_rows", |table| {
            table.id();
            table.foreign_id("import_draft_id").constrained().cascade_on_delete();
            table.integer("line");

            table.unique(["import_draft_id", "line"]);
        })
        .await
}
