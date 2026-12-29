use laravel::db::Transaction;
use laravel::db::schema::Blueprint;

/// Every backup made before stays plain and without a second copy, which is what these columns say when empty.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB commit every statement, so each step checks whether an earlier run already took it...
    for table in ["backup_destinations", "backups", "self_backups"] {
        add_column(tx, table, "encryption_key_id", |table| {
            table.foreign_id("encryption_key_id").nullable();
        })
        .await?;
    }

    for table in ["backup_plans", "self_backup_plans"] {
        add_column(tx, table, "copy_destination_id", |table| {
            table.foreign_id("copy_destination_id").nullable();
        })
        .await?;
    }

    Ok(())
}

async fn add_column(
    tx: &mut Transaction<'_>,
    table: &str,
    column: &str,
    define: impl FnOnce(&mut Blueprint),
) -> laravel::Result<()> {
    // The tables of Layer8's own backups come from a track whose migrations can run after these...
    if tx.schema().has_table(table).await? && !tx.schema().has_column(table, column).await? {
        tx.schema().alter(table, define).await?;
    }

    Ok(())
}
