use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("calendar_feeds").await?;

    tx.schema()
        .create("calendar_feeds", |table| {
            table.id();
            table.foreign_id("user_id").unique().constrained().cascade_on_delete();
            table.string("token_hash").length(64).unique();
            table.timestamp_tz("created_at");
            table.timestamp_tz("read_at").nullable();
        })
        .await
}
