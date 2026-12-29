use laravel::db::Transaction;

const TABLE: &str = "api_tokens";

/// Each column is added by itself and only when it's missing, because MySQL and MariaDB keep what a failed run
/// already added. No token from before was taken back by someone else, since those were deleted.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if !tx.schema().has_column(TABLE, "revoked_at").await? {
        tx.schema()
            .alter(TABLE, |table| {
                table.timestamp("revoked_at").nullable();
            })
            .await?;
    }

    if !tx.schema().has_column(TABLE, "revoked_by").await? {
        tx.schema()
            .alter(TABLE, |table| {
                table.string("revoked_by").length(255).nullable();
            })
            .await?;
    }

    Ok(())
}
