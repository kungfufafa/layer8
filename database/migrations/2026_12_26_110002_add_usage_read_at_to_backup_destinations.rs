use laravel::db::Transaction;

const TABLE: &str = "backup_destinations";

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_column(TABLE, "usage_read_at").await? {
        tx.schema()
            .alter(TABLE, |table| {
                table.timestamp_tz("usage_read_at").nullable();
            })
            .await?;
    }

    // Space read before this column is dated by the latest check, the nearest time that was kept...
    tx.query(
        "UPDATE backup_destinations SET usage_read_at = checked_at WHERE usage_read_at IS NULL \
        AND (used_bytes IS NOT NULL OR free_bytes IS NOT NULL OR total_bytes IS NOT NULL)",
    )
    .statement()
    .await?;

    Ok(())
}
