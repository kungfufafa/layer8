use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("monitors", |table| {
            table.id();
            for parent in ["subdomain_id", "compute_node_id", "data_store_id"] {
                table
                    .foreign_id(parent)
                    .nullable()
                    .unique()
                    .constrained()
                    .cascade_on_delete();
            }
            table.text("name").nullable();
            table.text("address").nullable();
            table.boolean("is_paused").default(false);
            table.enumeration("status", ["pending", "up", "down"]).default("pending");
            table.integer("usual_status").nullable();
            table.timestamp_tz("changed_at").nullable();
            table.timestamp_tz("checked_at").nullable();
            table.timestamp_tz("failing_since").nullable();
            table.text("failure").nullable();
            table.integer("response_ms").nullable();
            table.timestamp_tz("certificate_expires_at").nullable();
            table.timestamp_tz("certificate_announced").nullable();
        })
        .await?;

    tx.schema()
        .create("monitor_hours", |table| {
            table.id();
            table.foreign_id("monitor_id").constrained().cascade_on_delete();
            table.timestamp_tz("hour").index();
            table.integer("checks");
            table.integer("failures");
            table.big_integer("response_ms");

            table.unique(["monitor_id", "hour"]);
        })
        .await?;

    tx.schema()
        .create("outages", |table| {
            table.id();
            table.foreign_id("monitor_id").constrained().cascade_on_delete();
            table.text("reason");
            table.timestamp_tz("started_at");
            table.timestamp_tz("ended_at").nullable();
            table.boolean("is_announced").default(false);
            table.boolean("is_end_announced").default(false);

            table.index(["monitor_id", "started_at"]);
        })
        .await?;

    tx.schema()
        .create("notification_channels", |table| {
            table.id();
            table.string("name").unique();
            table.text("token");
            table.text("chat_id");
            table.text("chat_name");
            table.big_integer("topic_id").nullable();
            table.boolean("is_silent").default(false);
            table.boolean("is_paused").default(false);
            table.text("timezone");
            table.text("down_message");
            table.text("up_message");
            table.text("certificate_message");
            table.timestamp_tz("sent_at").nullable();
            table.text("failure").nullable();
        })
        .await
}
