use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("ai_connections", |table| {
            table.id();
            table.string("name").unique();
            table.enumeration("provider", ["anthropic", "gemini", "openai_compatible"]);
            table.text("base_url").nullable();
            table.text("model");
            table.text("api_key").nullable();
            table.boolean("runs_weekly").default(false);
        })
        .await?;

    tx.schema()
        .create("evaluations", |table| {
            table.id();
            table
                .foreign_id("ai_connection_id")
                .nullable()
                .constrained()
                .null_on_delete();
            table.text("model");
            table.enumeration("status", ["running", "succeeded", "failed"]);
            table.text("summary").nullable();
            table.big_integer("input_tokens").nullable();
            table.big_integer("output_tokens").nullable();
            table.text("failure").nullable();
            table.timestamp_tz("started_at");
            table.timestamp_tz("finished_at").nullable();
        })
        .await?;

    tx.schema()
        .create("findings", |table| {
            table.id();
            table.foreign_id("evaluation_id").constrained().cascade_on_delete();
            table.enumeration("category", ["wrong_data", "missing_data", "structure", "advice"]);
            table.enumeration("severity", ["error", "warning", "info"]);
            table.text("title");
            table.text("explanation");
            table.jsonb("entities").default("[]");
            table.jsonb("suggestions").default("[]");
            table.timestamp_tz("dismissed_at").nullable();
        })
        .await
}
