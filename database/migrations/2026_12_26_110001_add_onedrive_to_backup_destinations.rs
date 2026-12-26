use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("backup_destinations", |table| {
            table
                .enumeration("kind", ["drive", "onedrive", "s3", "sftp", "ftp", "other"])
                .change();
        })
        .await
}
