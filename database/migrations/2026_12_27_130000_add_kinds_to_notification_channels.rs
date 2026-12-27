use laravel::db::Transaction;

const TABLE: &str = "notification_channels";

/// Each column is added by itself and only when it's missing, because MySQL and MariaDB keep what a failed run
/// already added. Every channel from before is a Telegram chat.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_column(TABLE, "kind").await? {
        tx.schema()
            .alter(TABLE, |table| {
                table
                    .enumeration("kind", ["telegram", "webhook", "email"])
                    .default("telegram");
            })
            .await?;
    }

    if !tx.schema().has_column(TABLE, "settings").await? {
        tx.schema()
            .alter(TABLE, |table| {
                table.text("settings").nullable();
            })
            .await?;
    }

    if !tx.schema().has_column(TABLE, "failed_at").await? {
        tx.schema()
            .alter(TABLE, |table| {
                table.timestamp_tz("failed_at").nullable();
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

    Ok(())
}
