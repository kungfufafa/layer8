use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // MySQL and MariaDB keep what a failed run made, which may lack its indexes...
    tx.schema().drop_if_exists("alert_sendings").await?;

    tx.schema()
        .create("alert_sendings", |table| {
            table.id();
            table
                .foreign_id("notification_channel_id")
                .constrained()
                .cascade_on_delete();
            table.text("payload");
            table.jsonb("subjects").default("[]");
            table.boolean("lasts").default(false);
            table.enumeration("state", ["queued", "sending", "sent", "failed", "dropped"]);
            table.integer("attempts").default(0);
            table.timestamp_tz("next_try_at");
            table.timestamp_tz("dispatched_at").nullable();
            table.timestamp_tz("claimed_at").nullable();
            table.string("claim").length(64).nullable();
            table.timestamp_tz("sent_at").nullable();
            table.text("failure").nullable();
            table.timestamp_tz("created_at");

            table.index(["state", "next_try_at"]);
            table.index(["claim"]);
        })
        .await
}
