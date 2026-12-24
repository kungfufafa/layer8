use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("server_connections", |table| {
            table.jsonb("discovery").default("{}");
        })
        .await
}
