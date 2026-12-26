use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep a table that a failed run made...
    if tx.schema().has_table("password_resets").await? {
        return Ok(());
    }

    tx.schema()
        .create("password_resets", |table| {
            table.id();
            table.foreign_id("user_id").unique().constrained().cascade_on_delete();
            table.string("token_hash").length(64).unique();
            table.timestamp("expires_at");
        })
        .await
}
