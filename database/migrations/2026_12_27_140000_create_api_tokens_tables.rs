use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("api_token_client").await?;
    tx.schema().drop_if_exists("api_tokens").await?;

    tx.schema()
        .create("api_tokens", |table| {
            table.id();
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.string("name").length(100);
            table.string("token_hash").length(64).unique();
            table.boolean("sees_all_clients").default(true);
            table.timestamp("expires_at").nullable();
            table.timestamp("last_used_at").nullable();
            table.timestamps();
        })
        .await?;

    tx.schema()
        .create("api_token_client", |table| {
            table.foreign_id("api_token_id").constrained().cascade_on_delete();
            table.foreign_id("client_id").constrained().cascade_on_delete();

            table.unique(["api_token_id", "client_id"]);
        })
        .await
}
