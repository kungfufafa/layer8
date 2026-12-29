use laravel::db::{self, Transaction, col, values};

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    if tx.schema().has_table("alert_sendings").await? {
        return Ok(());
    }

    let unsettled = db::table("outages")
        .filter(col("is_announced").eq(true) & col("is_end_announced").eq(false));
    if !unsettled.exists().await? {
        return Ok(());
    }

    if !tx.schema().has_column("outages", "down_before_sendings").await? {
        tx.schema()
            .alter("outages", |table| {
                table.boolean("down_before_sendings").default(false);
            })
            .await?;
    }

    unsettled.update(values! { down_before_sendings: true }).await?;

    Ok(())
}
