use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("linked_accounts", |table| {
            table
                .enumeration("source", ["cloudflare", "hostinger", "proxmox", "cpanel"])
                .change();
        })
        .await
}
