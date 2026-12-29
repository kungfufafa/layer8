use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

/// What happened before came from no import, which is what the column says when empty.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB commit every statement, so a run checks whether an earlier one already added it...
    if !tx.schema().has_column("change_history", "imported_from").await? {
        tx.schema()
            .alter("change_history", |table: &mut Blueprint| {
                table.string("imported_from").nullable();
            })
            .await?;
    }

    Ok(())
}
