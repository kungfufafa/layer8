use laravel::db::{self, Transaction, col, values};
use laravel::time::Timestamp;

/// Whoever could already log in knows their way around, so only people added from now on are walked through.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep a column that a failed run added...
    if !tx.schema().has_column("users", "onboarded_at").await? {
        tx.schema()
            .alter("users", |table| {
                table.timestamp("onboarded_at").nullable();
            })
            .await?;
    }

    let users: Vec<(u64, Timestamp)> = db::table("users")
        .select(["id", "created_at"])
        .filter(col("onboarded_at").is_null())
        .get()
        .await?;
    for (id, created_at) in users {
        db::table("users")
            .filter(col("id").eq(id))
            .update(values! { onboarded_at: created_at })
            .await?;
    }

    Ok(())
}
