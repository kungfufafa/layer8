use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("client_user").await?;

    tx.schema()
        .create("client_user", |table| {
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("client_id").constrained().cascade_on_delete();

            table.unique(["user_id", "client_id"]);
        })
        .await
}
