use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("announcements", |table| {
            table.id();
            table.string("subject");
            table.string("stage");

            table.unique(["subject", "stage"]);
        })
        .await
}
