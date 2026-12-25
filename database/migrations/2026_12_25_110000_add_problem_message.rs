use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("notification_channels", |table| {
            table
                .text("problem_message")
                .default("🟠 <b>{nama}</b>\n{alasan}\n\n{daftar}\n\n{link}");
        })
        .await
}
