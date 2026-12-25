use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("users", |table| {
            table.enumeration("role", ["admin", "editor", "viewer"]).default("viewer");
        })
        .await?;

    // Everyone could do everything before, and nobody may lose that...
    tx.query("UPDATE users SET role = 'admin'").statement().await?;

    Ok(())
}
