use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("project_user").await?;

    tx.schema()
        .create("project_user", |table| {
            table.foreign_id("user_id").constrained().cascade_on_delete();
            table.foreign_id("project_id").constrained().cascade_on_delete();

            table.unique(["user_id", "project_id"]);
        })
        .await
}
