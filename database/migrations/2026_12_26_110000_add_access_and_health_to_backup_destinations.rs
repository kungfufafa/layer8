use laravel::db::Transaction;

const TABLE: &str = "backup_destinations";

/// Each column is added by itself and only when it's missing, because MySQL and MariaDB keep what a failed run
/// already added.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Google Drive only ever asked to see the files that Layer8 made itself...
    if !tx.schema().has_column(TABLE, "access").await? {
        tx.schema()
            .alter(TABLE, |table| {
                table
                    .enumeration("access", ["backups_only", "all_files"])
                    .default("backups_only");
            })
            .await?;
    }

    if !tx.schema().has_column(TABLE, "failing_since").await? {
        tx.schema()
            .alter(TABLE, |table| {
                table.timestamp_tz("failing_since").nullable();
            })
            .await?;
    }

    for column in ["used_bytes", "free_bytes", "total_bytes"] {
        if !tx.schema().has_column(TABLE, column).await? {
            tx.schema()
                .alter(TABLE, |table| {
                    table.big_integer(column).nullable();
                })
                .await?;
        }
    }

    Ok(())
}
